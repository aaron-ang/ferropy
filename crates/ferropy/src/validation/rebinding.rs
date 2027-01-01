//! Check reads of variables that another function can rebind.

use ruff_python_ast::{ExprName, Operator, StmtAugAssign, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{FileScopeId, semantic_index};
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type},
};

use super::Validator;
use crate::{
    analysis::{
        aliases::InferredType,
        closure::{self, Binding},
        decorators,
        literals::Uses,
        rebinding,
    },
    hir::resolve::builtins,
    program::Module,
    rust_type::{self, RustType},
    syntax::Unsupported,
};

impl<'a, 'db> Validator<'a, 'db> {
    // ty narrows the variables that a function reads from the scopes around it
    // as if no code could bind them before the function ends, but the code
    // that drives a generator or a coroutine runs whenever it suspends. Accept
    // a variable that this code can bind only where each read allows for every
    // value.
    pub(super) fn check_resumed(&mut self, def: &'a StmtFunctionDef) {
        let enclosing: Vec<&StmtFunctionDef> = self.enclosing.iter().map(|(def, _)| *def).collect();
        for variable in closure::rebound(self.model, self.parsed, &enclosing, def) {
            let narrowed = variable.reads.iter().find(|read| {
                read.inferred_type(self.model).is_some()
                    && self.fits(read, &variable.bindings) != Some(true)
            });
            if let Some(read) = narrowed {
                let construct = format!(
                    "function that suspends and reads `{}`, which may hold another value when the function resumes",
                    read.id
                );
                self.unsupported(read.range(), &Unsupported::new(construct, true));
            }
        }
    }

    // ty keeps a variable's narrowed type across a call, which can run a
    // function that rebinds the variable. Accept a read only at a type that
    // fits every binding, up to a literal value that nothing depends on. The emitter resolves functions, classes and
    // imports by name, so nothing may rebind one.
    pub(super) fn check_rebound(&mut self) {
        let rebound = &self.rebound[self.module];
        let suite = self.parsed.suite();
        for ((scope, name), bindings) in rebound.iter() {
            let holder = self.function_scope(*scope);
            let bindings = closure::bindings_at(holder, suite, bindings);
            if bindings
                .iter()
                .any(|binding| self.function_binding(binding))
            {
                let construct =
                    format!("rebinding `{name}`, which a function, class or import binds,");
                for range in rebinding::declarations(suite, name) {
                    self.unsupported(range, &Unsupported::new(construct.clone(), false));
                }
            }
        }
        for read in rebinding::reads(self.model, suite, rebound) {
            let Some(((holder, _), bindings)) = rebound.find(self.model, read) else {
                continue;
            };
            if read.inferred_type(self.model).is_none() {
                continue;
            }
            let bindings = closure::bindings_at(self.function_scope(holder), suite, bindings);
            if bindings
                .iter()
                .any(|binding| self.function_binding(binding))
            {
                continue;
            }
            if let Some(ty) = read.inferred_type(self.model)
                && self.check_self(read.range(), ty, &read.id)
            {
                continue;
            }
            let exact = self.fits(read, &bindings);
            if exact.is_none_or(|exact| !exact && self.literals_decide()) {
                let construct = format!(
                    "narrowing `{}`, which a function can rebind, instead of a local variable",
                    read.id
                );
                self.unsupported(read.range(), &Unsupported::new(construct, false));
            }
        }
    }

    // Check a read, at `range` and of type `ty`, of the variable `name` of
    // `module`, which a function there can rebind at any time.
    pub(super) fn check_outside(
        &mut self,
        range: TextRange,
        ty: Option<Type<'db>>,
        module: Option<usize>,
        name: &str,
    ) {
        let (Some(ty), Some(module)) = (ty, module) else {
            return;
        };
        let Some(bindings) = self.rebound[module].global(name) else {
            return;
        };
        if self.check_self(range, ty, name) {
            return;
        }
        let Module { model, parsed, .. } = &self.program.modules[module];
        let bindings = closure::bindings_at(None, parsed.suite(), bindings);
        if self
            .accepts(ty, model, &bindings)
            .is_none_or(|exact| !exact && self.literals_decide())
        {
            let construct = format!(
                "narrowing `{name}`, which a function of `{}` can rebind, instead of a local variable",
                self.program.modules[module].name
            );
            self.unsupported(range, &Unsupported::new(construct, false));
        }
    }

    // Reject a read, at `range` and of type `ty`, of the variable `name` that
    // a function can rebind, when `ty` is the `Self` of another method, and
    // report whether it is. ty exposes the class it means only as text.
    fn check_self(&mut self, range: TextRange, ty: Type<'db>, name: &str) -> bool {
        let db = self.model.db();
        let names_self = |ty: &Type<'db>| {
            // The text of a literal value can hold anything.
            !matches!(ty, Type::LiteralValue(_))
                && ty
                    .display(db, &self.environment)
                    .to_string()
                    .contains("Self@")
        };
        let found = match ty {
            Type::Union(union) => union.elements(db).iter().any(names_self),
            _ => names_self(&ty),
        };
        if found {
            let construct = format!("reading `{name}` as the `Self` of the method that assigns it");
            self.unsupported(range, &Unsupported::new(construct, false));
        }
        found
    }

    // Report whether ty decides any code of the program from a literal value
    // that a variable or a call has. The value of a stale read can reach such
    // code through other names, arguments and results.
    fn literals_decide(&self) -> bool {
        self.program
            .modules
            .iter()
            .any(|module| Uses::in_body(&module.model, module.parsed.suite()).decide())
    }

    fn function_scope(&self, scope: FileScopeId) -> Option<&'a StmtFunctionDef> {
        let db: &dyn ty_python_core::Db = self.model.db();
        let index = semantic_index(db, self.model.program_file());
        let function = index.scope(scope).node().as_function()?;
        Some(function.node(self.parsed))
    }

    // Report whether a variable that `read` reads through a shared cell can
    // hold the value of each of `bindings` at the type ty gives the read:
    // `Some(true)` when ty's type accepts every binding, `Some(false)` when
    // each other binding only has the same scalar Rust type, so code that ty
    // decides from a literal value may be wrong, and `None` otherwise.
    pub(super) fn fits(&self, read: &ExprName, bindings: &[Binding]) -> Option<bool> {
        self.accepts(read.inferred_type(self.model)?, self.model, bindings)
    }

    // Report the same for a read of type `ty` and bindings in the module of
    // `model`.
    fn accepts(
        &self,
        ty: Type<'db>,
        model: &SemanticModel<'db>,
        bindings: &[Binding],
    ) -> Option<bool> {
        let db = self.model.db();
        let kind = self.rust_type(ty).ok().filter(|&kind| scalar(kind));
        let mut exact = true;
        for binding in bindings {
            let bound = match binding {
                Binding::Name(target) => vec![target.inferred_type(model)?],
                Binding::Augmented(assign) => self.augmented(assign, model)?,
                Binding::Parameter(parameter) => {
                    vec![parameter.as_parameter().inferred_type(model)?]
                }
                Binding::Handler(handler) => vec![handler.inferred_type(model)?],
                Binding::Function(def) => vec![def.inferred_type(model)?],
                Binding::Capture | Binding::Other => return None,
            };
            for bound in bound {
                if bound.is_assignable_to(db, &self.environment, ty) {
                    continue;
                }
                let other = self.rust_type(bound).ok()?;
                if !kind.is_some_and(|kind| kind.join(other) == kind) {
                    return None;
                }
                exact = false;
            }
        }
        Some(exact)
    }

    // The types that cover the result of an augmented assignment, or `None`
    // for a result that the types of the operands do not show.
    fn augmented(
        &self,
        assign: &StmtAugAssign,
        model: &SemanticModel<'db>,
    ) -> Option<Vec<Type<'db>>> {
        let db = self.model.db();
        let class = |class: KnownClass| class.to_instance(db, &self.environment);
        let represented = |ty| self.rust_type(ty).ok();
        let target = assign.target.inferred_type(model)?;
        let value = assign.value.inferred_type(model)?;
        let bitwise = matches!(
            assign.op,
            Operator::BitAnd | Operator::BitOr | Operator::BitXor
        );
        let exponent = builtins::signed_literal(&assign.value);
        let element = |ty: Type<'db>| {
            [KnownClass::Set, KnownClass::FrozenSet]
                .into_iter()
                .find_map(|class| rust_type::specialization(db, &self.environment, ty, class))
                .and_then(|specialization| specialization.types(db).first().copied())
        };
        Some(match (represented(target)?, represented(value)?) {
            _ if assign.op == Operator::MatMult => return None,
            _ if assign.op == Operator::Pow && exponent.is_none() => return None,
            (RustType::String, _) => vec![class(KnownClass::Str)],
            (RustType::Bytes, _) => vec![class(KnownClass::Bytes)],
            // These change the target and store it again.
            (RustType::List | RustType::Set, _) => vec![target],
            (RustType::FrozenSet, _)
                if matches!(assign.op, Operator::BitAnd | Operator::Sub)
                    || element(value)?.is_assignable_to(
                        db,
                        &self.environment,
                        element(target)?,
                    ) =>
            {
                vec![target]
            }
            (left, RustType::String) if left.is_numeric() => vec![class(KnownClass::Str)],
            (left, RustType::Bytes) if left.is_numeric() => vec![class(KnownClass::Bytes)],
            (left, RustType::List) if left.is_numeric() => vec![value],
            (RustType::Bool, RustType::Bool) if bitwise => vec![class(KnownClass::Bool)],
            (RustType::Bool | RustType::Int, RustType::Bool | RustType::Int) => {
                let divides = assign.op == Operator::Div
                    || assign.op == Operator::Pow && exponent.is_some_and(|exponent| exponent < 0);
                vec![class(if divides {
                    KnownClass::Float
                } else {
                    KnownClass::Int
                })]
            }
            (RustType::Complex, right) if right.is_numeric() => vec![class(KnownClass::Complex)],
            (left, RustType::Complex) if left.is_numeric() => vec![class(KnownClass::Complex)],
            (left, right) if left.is_numeric() && right.is_numeric() => {
                let mut types = vec![class(KnownClass::Float)];
                if left == RustType::Number || right == RustType::Number {
                    types.extend([target, value, class(KnownClass::Int)]);
                }
                types
            }
            _ => return None,
        })
    }

    // Report whether `binding` binds a function, a class or another value
    // that no cell holds: anything but an assignment to a name, a parameter,
    // or a decorated `def`.
    pub(super) fn function_binding(&self, binding: &Binding) -> bool {
        match binding {
            Binding::Other => true,
            Binding::Function(def) => !decorators::decorated(self.program, self.module, def),
            _ => false,
        }
    }
}

// Report whether values of `ty` hold no other values that ty types, so a
// value of a literal type acts as any other of its kind.
fn scalar(ty: RustType) -> bool {
    match ty {
        RustType::Optional(inner) => scalar(*inner),
        RustType::String | RustType::Bytes | RustType::None => true,
        _ => ty.is_numeric(),
    }
}

#[cfg(test)]
mod tests;
