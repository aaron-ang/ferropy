//! Check generators and the variables that hold them.

use std::{collections::HashSet, mem};

use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprGenerator, ExprName, StmtAnnAssign, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::types::{KnownClass, Type};

use super::Validator;
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Lookup, Role},
        closure,
        dunder::Dunder,
        exceptions,
        literals::Uses,
    },
    rust_type::{self, Class, RustType},
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
    // Check an expression whose value is a generator or an `Iterable`,
    // which only a holder can take, and report whether it is a generator
    // expression, whose parts this visits.
    pub(super) fn generator(&mut self, expr: &'a Expr) -> bool {
        if let Expr::Generator(generator) = expr
            && analysis::awaits_in(&generator.generators, &[&generator.elt])
        {
            // An asynchronous generator is a value like any other.
            self.visit_suspended(expr, generator);
            return true;
        }
        let literal = expr.is_generator_expr();
        let read = match expr {
            Expr::Name(name) => name.ctx.is_load(),
            Expr::Attribute(attribute) => attribute.ctx.is_load(),
            Expr::Subscript(subscript) => subscript.ctx.is_load(),
            Expr::Starred(starred) => starred.ctx.is_load(),
            _ => true,
        };
        let handle = if literal {
            Some(RustType::Generator)
        } else {
            read.then(|| self.handle(expr)).flatten()
        };
        let Some(handle) = handle else {
            return false;
        };
        if !self.holders.contains(&expr.range()) {
            if handle == RustType::Iterable {
                self.unsupported(expr.range(), &syntax::misplaced_iterable());
            } else if !literal || !self.check_syntax(expr) {
                self.unsupported(expr.range(), &syntax::misplaced_generator());
            }
            if literal {
                visitor::walk_expr(self, expr);
            }
            return literal;
        }
        if let Expr::Generator(generator) = expr {
            self.visit_suspended(expr, generator);
        }
        literal
    }

    fn visit_suspended(&mut self, expr: &'a Expr, generator: &'a ExprGenerator) {
        if !self.check_syntax(expr) {
            self.check_shared(generator);
        }
        // The generator can run after the clause ends, which unbinds the
        // exception.
        let clauses = mem::take(&mut self.clauses);
        self.visit_consumed(expr, generator);
        self.clauses = clauses;
    }

    // ty types the code of a generator expression with the values the
    // variables it reads hold when the scope creates it, though a variable
    // the scope shares with it may change before it runs.
    // Accept a shared variable only where each value the scope can bind
    // has ty's type, up to the literal value of a scalar, which only a
    // subscript or code that ty proves never runs could depend on.
    // TODO: Delete this check once ty types those reads with every value
    // (astral-sh/ty#4876).
    fn check_shared(&mut self, generator: &ExprGenerator) {
        let shared = closure::shared(self.model, self.parsed, generator);
        let pruned = !shared.is_empty() && analysis::prunes(self.model, generator.range());
        let uses = Uses::in_generator(self.model, generator);
        for variable in &shared {
            for read in &variable.reads {
                if read.inferred_type(self.model).is_none() {
                    continue;
                }
                let Some(exact) = self.fits(read, &variable.bindings) else {
                    self.reject_shared(read);
                    break;
                };
                if !exact && (pruned || uses.contains(read.range())) {
                    self.reject_shared(read);
                    break;
                }
            }
        }
    }

    fn reject_shared(&mut self, read: &ExprName) {
        let construct = format!(
            "generator expression that reads `{}`, which may hold another type when the generator runs",
            read.id
        );
        self.unsupported(read.range(), &Unsupported::new(construct, true));
    }

    // Visit an assigned value. A generator may be assigned to a variable,
    // but not unpacked or assigned to several targets.
    pub(super) fn visit_assigned(&mut self, targets: &[Expr], value: &'a Expr) {
        if let [Expr::Name(target)] = targets {
            self.holders.insert(value.range());
            self.check_generator_binding(target, value);
        }
        for target in targets {
            self.check_unpacking(target, value);
        }
        if let [Expr::Tuple(_) | Expr::List(_)] = targets {
            self.visit_iterated(value);
        } else {
            self.visit_expr(value);
        }
    }

    // A variable's storage holds a generator or an `Iterable` only if every
    // value bound to the variable is one of them, since no tagged value holds
    // either. Functions can also bind it through `global` and `nonlocal`.
    fn check_generator_binding(&mut self, target: &ExprName, value: &Expr) {
        let Some(handle) = self.handle(value) else {
            return;
        };
        let own = [target.range()];
        let targets = self.rebound[self.module]
            .find(self.model, target)
            .map_or(&own[..], |(_, bindings)| bindings);
        let mixed = targets
            .iter()
            .flat_map(|&target| closure::binding_values(self.model, self.parsed, target))
            .any(|value| value.and_then(|value| self.handle(value)).is_none());
        if mixed {
            let kind = if handle == RustType::Iterable {
                "an `Iterable` value"
            } else {
                "a generator"
            };
            let construct = format!(
                "variable `{}` that holds {kind} and another value",
                target.id
            );
            self.unsupported(target.range(), &Unsupported::new(construct, false));
        }
    }

    // The representation of a generator or an `Iterable`, which only
    // holders take.
    pub(super) fn handle(&self, expr: &Expr) -> Option<RustType> {
        let ty = expr.inferred_type(self.model)?;
        self.rust_type(ty)
            .ok()
            .filter(|ty| matches!(ty, RustType::Generator | RustType::Iterable))
    }

    // The method of a generator or a coroutine that `callee` names, if the emitter calls it.
    pub(super) fn generator_method(&self, callee: &'a Expr) -> Option<&'a str> {
        let Expr::Attribute(attr) = callee else {
            return None;
        };
        let name = attr.attr.as_str();
        let found = matches!(name, "send" | "throw" | "close")
            && matches!(
                self.receiver(attr),
                Some(RustType::Generator | RustType::Coroutine)
            )
            && !self.ty_errors.contains(&attr.range());
        found.then_some(name)
    }

    // Report whether `call` calls the `throw` of a generator or a coroutine.
    pub(super) fn throws(&self, call: &'a ExprCall) -> bool {
        self.generator_method(&call.func) == Some("throw")
    }

    // Check the arguments of a call of `throw`.
    pub(super) fn visit_thrown(&mut self, call: &'a ExprCall) {
        if let [exception] = call.arguments.args.as_ref() {
            self.visit_raised(exception);
        } else {
            let construct = "`throw` with several arguments";
            self.unsupported(call.range(), &Unsupported::new(construct, false));
        }
    }

    // Check the iterable that a `yield from` delegates to.
    pub(super) fn visit_delegate(&mut self, value: &'a Expr) {
        self.check_iterated(value);
        if let Some(class) = self.forwarding(value, false) {
            let construct = format!(
                "`yield from` over a value that may be an object of `{}`, which has `send`, `throw` or `close`",
                self.classes.entries[class].statement.name
            );
            self.unsupported(value.range(), &Unsupported::new(construct, false));
        }
        self.holders.insert(value.range());
        if !self.visit_iterable_source(value) {
            self.visit_expr(value);
        }
    }

    // Find a class of the program whose objects `value` may give as iterators
    // and that has a method to which `yield from` forwards what the consumer
    // sends. The runtime forwards only to generators. `restarts` tells that `iter`
    // made the iterator, whose own `__iter__` then runs too.
    fn forwarding(&self, value: &Expr, restarts: bool) -> Option<usize> {
        if let Expr::Call(call) = value {
            // The iterators of these builtins have none of the methods.
            let plain = ["enumerate", "zip", "map", "filter"]
                .iter()
                .any(|name| analysis::builtin(self.model, &call.func, name));
            if plain || self.makes_generator(&call.func) {
                return None;
            }
            if let [iterable] = call.arguments.args.as_ref()
                && analysis::builtin(self.model, &call.func, "iter")
            {
                return self.forwarding(iterable, true);
            }
            if let [source] = call.arguments.args.as_ref()
                && analysis::builtin(self.model, &call.func, "reversed")
                && self.reverses_builtin(source)
            {
                return None;
            }
        }
        let ty = value.inferred_type(self.model)?;
        let mut parts = rust_type::elements(self.model.db(), ty).into_iter();
        parts.find_map(|part| self.forwarding_part(part, restarts))
    }

    // Report whether `source` is a range, a dict view or a built-in container,
    // whose `reversed` is an iterator of Python. An object of the program
    // chooses its own.
    fn reverses_builtin(&self, source: &Expr) -> bool {
        self.iterable_source(source)
            || source.inferred_type(self.model).is_some_and(|ty| {
                matches!(
                    self.rust_type(ty),
                    Ok(RustType::String
                        | RustType::Bytes
                        | RustType::List
                        | RustType::Dict
                        | RustType::Tuple)
                )
            })
    }

    fn forwarding_part(&self, ty: Type, restarts: bool) -> Option<usize> {
        let forwards = |class: usize| {
            self.classes.defined(class, Dunder::Next).is_some()
                && ["send", "throw", "close"]
                    .iter()
                    .any(|name| self.classes.sharing(class, name).next().is_some())
        };
        let any = || (0..self.classes.entries.len()).find(|&class| forwards(class));
        match self.rust_type(ty).ok()? {
            found @ (RustType::Object(_) | RustType::Union(_)) => {
                let classes = &self.program.classes;
                let mut pending: Vec<_> =
                    classes.concrete(found.receivers()?).into_iter().collect();
                let mut seen = HashSet::new();
                while let Some(class) = pending.pop() {
                    let Some((owner, iter)) = self.classes.defined(class, Dunder::Iter) else {
                        continue;
                    };
                    if !seen.insert(class) || analysis::yields(iter) {
                        continue;
                    }
                    let Some(iterator) = self.iterator_class(owner, iter) else {
                        return any();
                    };
                    if let Some(found) = classes.family(iterator).find(|&class| forwards(class)) {
                        return Some(found);
                    }
                    if restarts {
                        pending.extend(classes.family(iterator));
                    }
                }
                None
            }
            RustType::Generator if self.is_generator(ty) => None,
            // A type variable is a tagged value.
            RustType::Generator | RustType::Iterable | RustType::Value => any(),
            _ => None,
        }
    }

    // Report whether `ty` is a generator rather than another iterator.
    fn is_generator(&self, ty: Type) -> bool {
        let db = self.model.db();
        let environment = self.model.program_environment();
        [KnownClass::Generator, KnownClass::GeneratorType]
            .into_iter()
            .any(|class| ty.known_specialization(db, &environment, class).is_some())
    }

    // Report whether `callee` names a function of the program that yields, or a
    // method that yields in every class that the receiver can have.
    fn makes_generator(&self, callee: &Expr) -> bool {
        if let Expr::Attribute(attr) = callee
            && let Some((class, _)) = attr
                .value
                .inferred_type(self.model)
                .and_then(|ty| self.classes.exact(self.model, ty, self.class))
        {
            let name = self.classes.mangled(self.class, &attr.attr);
            return self.program.classes.family(class).all(|concrete| {
                matches!(
                    self.classes.lookup(concrete, &name),
                    Lookup::Function {
                        def,
                        role: Role::Method | Role::Static | Role::Class,
                        ..
                    } if analysis::yields(def)
                )
            });
        }
        let db = self.model.db();
        let Some(ty @ Type::FunctionLiteral(_)) = callee.inferred_type(self.model) else {
            return false;
        };
        let definition = ty
            .definition(db, &self.environment)
            .and_then(|found| found.definition());
        definition.is_some_and(|definition| {
            let DefinitionKind::Function(def) = definition.kind(db) else {
                return false;
            };
            self.own_function(callee)
                && self
                    .program
                    .module_index(definition.file(db))
                    .is_some_and(|module| {
                        analysis::yields(def.node(&self.program.modules[module].parsed))
                    })
        })
    }

    // The class of the program whose objects, or those of its subclasses, the
    // `__iter__` in the body of the class `owner` returns by its annotation.
    fn iterator_class(&self, owner: usize, iter: &StmtFunctionDef) -> Option<usize> {
        let entry = &self.classes.entries[owner];
        let model = &self.program.modules[entry.module].model;
        let ty = iter.returns.as_deref()?.inferred_type(model)?;
        let (class, on_class) = self.classes.exact(model, ty, Some(owner))?;
        (!on_class).then_some(class)
    }

    // Report whether `attr` is the `value` of a `StopIteration`.
    pub(super) fn reads_stop_value(&self, attr: &ExprAttribute) -> bool {
        let built_in = |class: &Class| {
            let found = self.classes.lookup(class.index, "value");
            matches!(found, Lookup::Exception(_))
        };
        &attr.attr == "value"
            && match self.receiver(attr) {
                Some(RustType::Exception) => attr
                    .value
                    .inferred_type(self.model)
                    .is_some_and(|ty| exceptions::instance_of(self.model, ty, "StopIteration")),
                Some(RustType::Object(class)) => built_in(class),
                Some(RustType::Union(union)) => union.members.iter().all(|class| built_in(class)),
                _ => false,
            }
    }

    // Check an assignment of the `value` of a `StopIteration` to a variable
    // with an annotation, and report whether `assign` is one. ty knows no type
    // for the value, so the program converts it to the declared one.
    pub(super) fn stop_value(&mut self, assign: &'a StmtAnnAssign) -> bool {
        let Expr::Name(target) = assign.target.as_ref() else {
            return false;
        };
        let Some(Expr::Attribute(attr)) = assign.value.as_deref() else {
            return false;
        };
        if !self.reads_stop_value(attr) || analysis::is_final(self.model, target) {
            return false;
        }
        if matches!(
            self.handle(&assign.annotation),
            Some(RustType::Generator | RustType::Iterable)
        ) {
            let construct = "`value` of a `StopIteration` as a generator or an `Iterable`";
            self.unsupported(attr.range(), &Unsupported::new(construct, false));
        }
        self.visit_expr(&attr.value);
        true
    }

    // Check a returned value, which a function that returns an `Iterable`
    // may give as a `range` or a dict view.
    pub(super) fn visit_returned(&mut self, value: &'a Expr) {
        if let Some((def, _)) = self.enclosing.last()
            && analysis::yields(def)
        {
            // The annotation describes the generator, not this value.
            self.visit_expr(value);
            return;
        }
        self.holders.insert(value.range());
        let returns = self
            .enclosing
            .last()
            .and_then(|(def, _)| def.returns.as_deref());
        let iterable =
            returns.is_some_and(|returns| self.handle(returns) == Some(RustType::Iterable));
        if self.defers() {
            if analysis::builtin(self.model, value, "NotImplemented") {
                return;
            }
            if let Some(function) = analysis::classes::overridden(self.model, value) {
                self.deferred.insert(function.range());
            }
        }
        if !(iterable && self.visit_iterable_source(value)) {
            self.visit_expr(value);
        }
    }
}

#[cfg(test)]
mod tests;
