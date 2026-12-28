//! Collect signatures before bodies so recursive calls resolve.

use std::{mem, ptr, slice, str::FromStr};

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    AnyParameterRef, Expr, ExprCall, ExprStarred, Operator, Parameter, Parameters, Stmt,
    StmtClassDef, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use strum::IntoEnumIterator;
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type},
};

use super::{
    Crate, Emitter, Mismatch, Signature, Unsupported, classes,
    expr::{self, Typed},
    projection::Consumption,
    scope::Storage,
    state::{Capture, Fallback, Kind},
    stmt, stored,
};
use crate::analysis::{
    self,
    aliases::{self, InferredType},
    classes::Role,
    closure, decorators,
    dunder::Dunder,
    flow, rebinding,
};
use crate::exports;
use crate::rust_type::{self, Class, RustType};
use crate::syntax;

// The type that holds any argument an annotation admits, such as a `bool`
// for `int`. An annotation never coerces the argument.
pub(super) fn boundary(ty: RustType) -> RustType {
    match ty {
        // ty already expands float and complex annotations to numeric unions.
        RustType::Int => RustType::Number,
        RustType::Optional(inner) => boundary(*inner).optional(),
        other => other,
    }
}

// Report which parameters a function borrows. It reads its first `captured`
// ones by value, and a generator outlives the call.
fn borrows(params: &[RustType], captured: usize, yields: bool) -> Vec<bool> {
    let parameters = params.iter().enumerate();
    parameters
        .map(|(index, ty)| index >= captured && !ty.is_copy() && !yields)
        .collect()
}

// The type of a parameter that keeps the function it receives, instead of
// borrowing it for the call.
pub(super) fn held(ty: RustType) -> RustType {
    match ty {
        RustType::Callable(_) => RustType::Function,
        other => other,
    }
}

// Report whether running a top-level statement cannot call any function.
// An imported module cannot reach this one, for the reasons `finals::inert`
// gives. A def runs its decorators and defaults, and before Python 3.14 its
// annotations and those of annotated assignments, while a subscript target
// can call a function even with a literal value.
fn call_free(model: &SemanticModel, stmt: &Stmt, marker: bool, reads: Reads) -> bool {
    let plain_value = |expr: &Expr| CallFree::check(expr, reads);
    match stmt {
        _ if aliases::type_name(model, stmt).is_some() => true,
        Stmt::FunctionDef(def) => {
            (marker
                || decorators::overload(model, def)
                || decorators::running(model, def).is_empty())
                && def
                    .parameters
                    .iter_non_variadic_params()
                    .filter_map(|param| param.default.as_deref())
                    .all(&plain_value)
                && def
                    .parameters
                    .iter()
                    .filter_map(AnyParameterRef::annotation)
                    .chain(def.returns.as_deref())
                    .all(plain_annotation)
        }
        // The gate accepts only bases without hooks.
        Stmt::ClassDef(class) => {
            class.bases().iter().all(plain_annotation)
                && class.keywords().is_empty()
                && class.body.iter().all(|stmt| {
                    let decorated = matches!(stmt, Stmt::FunctionDef(def)
                            if !decorators::overload(model, def)
                                && analysis::classes::role(model, def) == Role::Decorated);
                    !decorated && call_free(model, stmt, true, reads)
                })
        }
        Stmt::Pass(_) | Stmt::Import(_) | Stmt::ImportFrom(_) => true,
        Stmt::Expr(s) => plain_value(&s.value),
        Stmt::Assign(s) => s.targets.iter().all(Expr::is_name_expr) && plain_value(&s.value),
        Stmt::AnnAssign(s) => {
            s.target.is_name_expr()
                && plain_annotation(&s.annotation)
                && s.value.as_deref().is_none_or(plain_value)
        }
        _ => false,
    }
}

// Report whether a def's defaults hold only literals and displays of them,
// which neither call a function nor read a name.
pub(super) fn literal_defaults(def: &StmtFunctionDef) -> bool {
    def.parameters
        .iter_non_variadic_params()
        .filter_map(|param| param.default.as_deref())
        .all(literal_display)
}

// Report whether an expression holds only literals and displays of them,
// which build builtin objects without calling any function. Hashing a
// literal set element or dict key runs no user code either.
fn literal_display(expr: &Expr) -> bool {
    CallFree::check(expr, Reads::None)
}

// Report whether an annotation names types with only names, attributes,
// subscripts, `|` unions and literals. Their hooks, such as
// `__class_getitem__` or a metaclass operator, cannot call this module's
// functions: the gate rejects them in the program's classes, so only imported
// classes define them, and an imported module cannot reach this one.
fn plain_annotation(expr: &Expr) -> bool {
    CallFree::check(expr, Reads::Annotation)
}

// What an expression may read besides literals and displays.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    None,
    // Reading a name raises at worst and calls no function.
    Names,
    Annotation,
}

struct CallFree {
    reads: Reads,
    free: bool,
}

impl CallFree {
    fn check(expr: &Expr, reads: Reads) -> bool {
        let mut visitor = Self { reads, free: true };
        visitor.visit_expr(expr);
        visitor.free
    }
}

impl Visitor<'_> for CallFree {
    fn visit_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::List(_) | Expr::Tuple(_) | Expr::Set(_) | Expr::Dict(_) => {
                visitor::walk_expr(self, expr);
            }
            Expr::Name(_) if self.reads != Reads::None => {}
            Expr::Attribute(_) | Expr::Subscript(_) if self.reads == Reads::Annotation => {
                visitor::walk_expr(self, expr);
            }
            Expr::BinOp(op) if self.reads == Reads::Annotation && op.op == Operator::BitOr => {
                visitor::walk_expr(self, expr);
            }
            _ if syntax::constant(expr) => {}
            Expr::EllipsisLiteral(_) => {}
            _ => self.free = false,
        }
    }
}

// What the class around a function passes as its first parameter.
#[derive(Clone, Copy, PartialEq)]
enum Implicit {
    None,
    // The class, which has no value: the code names it directly.
    Class,
    Object(RustType),
}

impl Emitter<'_, '_> {
    pub(super) fn declare_all(&mut self, suite: &[&Stmt]) -> Result<()> {
        let mut last_effect = TextSize::default();
        // A display hashes the value that a name holds, which runs the
        // `__hash__` and `__eq__` of the program's classes.
        let reads = if self.classes.compares() {
            Reads::None
        } else {
            Reads::Names
        };
        for &stmt in suite {
            let marker = matches!(stmt, Stmt::FunctionDef(def) if exports::marked(self.program, self.module, def));
            // Replacing a global can drop an object, whose `__del__` runs.
            let drops =
                self.classes.finalizes() && matches!(stmt, Stmt::Assign(_) | Stmt::AnnAssign(_));
            if drops || !call_free(&self.model, stmt, marker, reads) {
                last_effect = stmt.end();
            }
            if let Stmt::ClassDef(class) = stmt {
                self.declare_class(class, last_effect)?;
            }
            let body = slice::from_ref(stmt);
            for def in analysis::scope_functions(&self.model, body) {
                let key = def.name.to_string();
                let declared = self.declare(
                    def,
                    key.clone(),
                    None,
                    !direct(body, def),
                    last_effect,
                    None,
                );
                if self.undeclared(def, declared)? {
                    self.declare_nested(&mut vec![(def, key)])?;
                }
            }
        }
        Ok(())
    }

    // Declare a class, whose signature only says when its name is bound, and
    // the functions in its body.
    fn declare_class(&mut self, class: &StmtClassDef, last_effect: TextSize) -> Result<()> {
        let index = self.classes.defined_by(&self.model, class);
        let signature = Signature {
            module: self.module,
            name: class.name.to_string(),
            last_effect,
            index: self.functions.len(),
            block: false,
            captures: Vec::new(),
            params: Vec::new(),
            annotated: Vec::new(),
            borrowed: Vec::new(),
            names: Vec::new(),
            class_parameter: None,
            defaults: Vec::new(),
            returns: self.program.classes.object(index),
            needs_wide: false,
            stored: false,
        };
        self.functions.insert(class.name.to_string(), signature);
        // Each class that inherits a method has its own copy, whose `self` has
        // the type of that class's objects.
        for concrete in self.program.classes.family(index).collect::<Vec<_>>() {
            self.in_class(index, concrete, |scope| {
                for (def, key, role) in scope.methods(index, class) {
                    let key = classes::copy_key(key, index, concrete);
                    let declared = scope.declare(def, key, None, false, last_effect, Some(role));
                    scope.undeclared(def, declared)?;
                }
                Ok::<_, anyhow::Error>(())
            })?;
        }
        // The runtime calls these copies, which no code names.
        for name in Dunder::iter().filter(|name| name.called_by_runtime()) {
            if let Some((owner, _)) = self.classes.defined(index, name)
                && owner != index
            {
                let owner_class = &self.classes.entries[owner];
                let key =
                    classes::method_key(&owner_class.statement.name, name.into(), Role::Method);
                let key = classes::copy_key(key, owner, index);
                self.shared.inherited.insert((owner_class.module, key));
            }
        }
        Ok(())
    }

    // Declare the functions defined in the scope of the last function in
    // `chain`, which holds the functions around them outermost first with
    // their keys, and the functions nested in those.
    fn declare_nested(&mut self, chain: &mut Vec<(&StmtFunctionDef, String)>) -> Result<()> {
        let (outer, outer_key) = chain
            .last()
            .cloned()
            .expect("a function encloses nested ones");
        for nested in nested_functions(&self.model, outer) {
            let key = nested_key(&outer_key, &nested.name);
            let block = !direct(&outer.body, nested);
            let declared = self.captures(chain, nested).and_then(|captures| {
                self.declare(
                    nested,
                    key.clone(),
                    Some(captures),
                    block,
                    TextSize::default(),
                    None,
                )
            });
            if self.undeclared(nested, declared)? {
                chain.push((nested, key));
                self.declare_nested(chain)?;
                chain.pop();
            }
        }
        Ok(())
    }

    // Record a def that failed to declare in a rejected program, whose body
    // is then only checked, and report whether it declared.
    fn undeclared(&mut self, def: &StmtFunctionDef, declared: Result<()>) -> Result<bool> {
        let Err(error) = declared else {
            return Ok(true);
        };
        if !self.shared.rejected() {
            return Err(error);
        }
        self.shared.undeclared.push((self.module, def.name.range()));
        Ok(false)
    }

    // The values that `nested` reads from the functions in `chain` around
    // it, with their types, including those that the functions it calls
    // read.
    fn captures(
        &self,
        chain: &[(&StmtFunctionDef, String)],
        nested: &StmtFunctionDef,
    ) -> Result<Vec<(Capture, RustType)>> {
        let parsed = &self.program.modules[self.module].parsed;
        let yields = analysis::yields(nested);
        let mut captures: Vec<(Capture, RustType)> = Vec::new();
        for free in closure::free_names(&self.model, parsed, nested) {
            let name = free.name.id.as_str();
            let (binder, binder_key) = chain
                .iter()
                .find(|(outer, _)| Some(outer.range()) == free.binder)
                .ok_or_else(|| {
                    anyhow!(
                        "{}: capture from outside the enclosing functions",
                        self.location(free.name.start())
                    )
                })?;
            let found = if let Some(sibling) = self.functions.get(&nested_key(binder_key, name)) {
                sibling
                    .captures
                    .iter()
                    .map(|capture| Capture {
                        direct: false,
                        ..capture.clone()
                    })
                    .zip(sibling.params.iter().copied())
                    .collect()
            } else {
                // ty types a `Callable` parameter as a function, which
                // only its annotation gives a representation.
                let callable = binder
                    .parameters
                    .iter_non_variadic_params()
                    .find(|param| param.name() == name)
                    .and_then(|param| param.annotation())
                    .filter(|annotation| {
                        analysis::callable_annotation(&self.model, annotation).is_some()
                    });
                let ty = match callable {
                    Some(annotation) => self.annotation(annotation)?,
                    None => self.ty(free.name)?,
                };
                let capture = Capture {
                    local: name.to_owned(),
                    id: format!("{binder_key}.<locals>.{name}"),
                    direct: true,
                    cell: closure::shared_with_functions(&self.model, parsed, binder, name),
                };
                vec![(capture, ty)]
            };
            for (capture, ty) in found {
                // A cell and a generator outlive the call.
                let ty = if yields || capture.cell { held(ty) } else { ty };
                if let Some((known, _)) = captures
                    .iter_mut()
                    .find(|(known, _)| known.id == capture.id)
                {
                    known.direct |= capture.direct;
                } else {
                    captures.push((capture, ty));
                }
            }
        }
        Ok(captures)
    }

    // Report whether the emitter supports the kind of function `def` is. A
    // decorated function must be `top`, which the gate ensures.
    fn translates(&self, def: &StmtFunctionDef, role: Option<Role>, top: bool) -> bool {
        let args = &def.parameters;
        let plain = match role {
            None => top || !decorators::decorated(self.program, self.module, def),
            Some(Role::Static) => true,
            Some(Role::Decorated) if decorators::descriptor(&self.model, def).is_some() => false,
            Some(_) => !args.posonlyargs.is_empty() || !args.args.is_empty(),
        };
        plain && !def.is_async
    }

    // Declare a function under `key`. A nested function has captures, and
    // keeps the defaults its def evaluates in locals that it captures too. A
    // function in a class body has a role, which says what its first
    // parameter takes.
    fn declare(
        &mut self,
        def: &StmtFunctionDef,
        key: String,
        captures: Option<Vec<(Capture, RustType)>>,
        block: bool,
        last_effect: TextSize,
        role: Option<Role>,
    ) -> Result<()> {
        let args = &def.parameters;
        let implicit = role.is_some_and(|role| role != Role::Static);
        let top = captures.is_none() && !block;
        if !self.translates(def, role, top) {
            bail!(
                "{}: unsupported function signature",
                self.location(def.start())
            );
        }
        let yields = analysis::yields(def);
        let nested = captures.is_some();
        let mut captures = captures.unwrap_or_default();
        let mut params = Vec::new();
        let mut annotated = Vec::new();
        let mut names = Vec::new();
        let mut defaults = Vec::new();
        let mut class_parameter = None;
        for (index, param) in args.iter_non_variadic_params().enumerate() {
            let kind = kind(args, index);
            if implicit && index == 0 {
                let name = Some((param.name().to_string(), kind));
                // `cls` has no value: code in the class names it directly.
                if role == Some(Role::Class) {
                    class_parameter = name;
                } else {
                    let class = self.class.expect("a class holds its methods");
                    let ty = self.program.classes.exact(class);
                    params.push(ty);
                    annotated.push(ty);
                    names.push(name);
                    defaults.push(None);
                }
                continue;
            }
            let annotation = param.parameter.annotation.as_deref().ok_or_else(|| {
                anyhow!("{}: unannotated parameter", self.location(param.start()))
            })?;
            // Start with the annotation's representation. Only an `int`
            // (possibly optional) can widen when a caller supplies a `bool`.
            let mut ty = self.annotation(annotation)?;
            // A default and a generator outlive the call.
            if yields || param.default.is_some() {
                ty = held(ty);
            }
            annotated.push(ty);
            let default = match param.default.as_deref() {
                Some(default) => {
                    let captures = nested.then_some(&mut captures);
                    let local = default_key(classes::original(&key), param.name());
                    Some(self.declare_default(default, &mut ty, local, captures)?)
                }
                None => None,
            };
            params.push(ty);
            names.push(Some((param.name().to_string(), kind)));
            defaults.push(default);
        }
        for (param, kind, ty) in [
            (&args.vararg, Kind::Variadic, RustType::Tuple),
            (&args.kwarg, Kind::Keywords, RustType::Dict),
        ] {
            if let Some(param) = param {
                params.push(ty);
                annotated.push(ty);
                names.push(Some((param.name.to_string(), kind)));
                defaults.push(None);
            }
        }
        let count = captures.len();
        let (captures, types): (Vec<Capture>, Vec<RustType>) = captures.into_iter().unzip();
        annotated.splice(0..0, types.iter().copied());
        params.splice(0..0, types);
        names.splice(0..0, vec![None; count]);
        defaults.splice(0..0, vec![None; count]);
        let annotation = def
            .returns
            .as_deref()
            .ok_or_else(|| anyhow!("{}: unannotated return", self.location(def.start())))?;
        // The first definition keeps its signature, which its body emits with.
        if self.functions.contains_key(&key) {
            bail!("{}: duplicate function", self.location(def.start()));
        }
        let signature = Signature {
            module: self.module,
            name: key.clone(),
            last_effect,
            index: self.functions.len(),
            block,
            borrowed: borrows(&params, captures.len(), yields),
            captures,
            params,
            annotated,
            names,
            class_parameter,
            defaults,
            returns: self.declared_result(def, annotation, role)?,
            needs_wide: self.shared.kind == Crate::Library
                && self.module == 0
                && !nested
                && !block
                && exports::selected(self.program, def),
            stored: false,
        };
        self.functions.insert(key, signature);
        Ok(())
    }

    // Find how a call takes a parameter's default, whose type can widen the
    // parameter's type `ty`. The def stores a default that is not constant in
    // `local`, which a nested function adds to its captures.
    fn declare_default(
        &mut self,
        default: &Expr,
        ty: &mut RustType,
        local: String,
        captures: Option<&mut Vec<(Capture, RustType)>>,
    ) -> Result<Fallback> {
        if syntax::constant(default) {
            let value = self.expr(default)?;
            if ty.join(value.1) != *ty {
                *ty = boundary(*ty);
            }
            self.converted(value.clone(), *ty, default.start())?;
            return Ok(Fallback::Constant(value));
        }
        if ty.join(self.ty(default)?) != *ty {
            *ty = boundary(*ty);
        }
        let Some(captures) = captures else {
            return Ok(Fallback::Stored(local));
        };
        let capture = Capture {
            local: local.clone(),
            id: local.clone(),
            direct: false,
            cell: false,
        };
        captures.push((capture, *ty));
        Ok(Fallback::Captured(local))
    }

    // Poison unusable parameters so checking can continue after signature failure.
    pub(super) fn check_body(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        let parsed = &self.program.modules[self.module].parsed;
        for free in closure::free_names(&self.model, parsed, def) {
            self.poison(&free.name.id);
        }
        let implicit = self.implicit_parameter(def);
        for (index, param) in def.parameters.iter().enumerate() {
            match implicit {
                Implicit::Object(object) if index == 0 => {
                    self.bind_parameter(param.name(), object);
                    continue;
                }
                Implicit::Class if index == 0 => continue,
                _ => {}
            }
            let annotation = param.annotation().filter(|_| !param.is_variadic());
            match annotation.map(|annotation| self.ty(annotation)) {
                Some(Ok(ty)) => self.bind_parameter(param.name(), boundary(ty)),
                _ => self.poison(param.name()),
            }
        }
        let returns = def
            .returns
            .as_deref()
            .and_then(|annotation| self.return_type(annotation).ok());
        self.returns = Some(if analysis::yields(def) {
            RustType::None
        } else {
            returns.map_or(RustType::Value, boundary)
        });
        self.declared = rebinding::declared_globals(def);
        let body = self.block(&def.body);
        self.declared.clear();
        self.returns = None;
        self.finish_scope(0);
        body
    }

    // A function that never returns has no value to represent.
    fn return_type(&self, annotation: &Expr) -> Result<RustType> {
        if analysis::never(&self.model, annotation) {
            return Ok(RustType::None);
        }
        self.ty(annotation)
    }

    // A method that can return `NotImplemented` returns `None` for it.
    fn declared_result(
        &self,
        def: &StmtFunctionDef,
        annotation: &Expr,
        role: Option<Role>,
    ) -> Result<RustType> {
        let returns = self.return_type(annotation)?;
        let deferrable =
            role == Some(Role::Method) && Dunder::from_str(&def.name).is_ok_and(Dunder::can_defer);
        let defers = deferrable
            && self
                .class
                .zip(self.defining)
                .is_some_and(|(concrete, owner)| {
                    analysis::classes::defers(self.program, self.classes, concrete, owner, def)
                });
        Ok(if defers { returns.optional() } else { returns })
    }

    fn implicit_parameter(&self, def: &StmtFunctionDef) -> Implicit {
        let (Some(class), Some(defining)) = (self.class, self.defining) else {
            return Implicit::None;
        };
        match self.classes.role_of(defining, def).1 {
            Role::Static => Implicit::None,
            Role::Decorated if decorators::descriptor(&self.model, def).is_some() => Implicit::None,
            Role::Class => Implicit::Class,
            _ => Implicit::Object(self.program.classes.exact(class)),
        }
    }

    // A tagged return type joins any union, so check ty's type for `None`.
    fn returns_none(&self, def: &StmtFunctionDef) -> bool {
        let db = self.model.db();
        let Some(ty) = def
            .returns
            .as_deref()
            .and_then(|annotation| annotation.inferred_type(&self.model))
        else {
            return false;
        };
        match ty {
            Type::Union(union) => union.elements(db).iter().any(|item| item.is_none(db)),
            _ => ty.is_none(db),
        }
    }

    pub(super) fn function(&mut self, def: &StmtFunctionDef, key: &str) -> Result<TokenStream> {
        let sig = self.functions[key].clone();
        self.function = Some(sig.name.clone());
        let item = self.emit_function(def, &sig, &sig.id(), &sig.params, sig.returns);
        self.function = None;
        item
    }

    // Emit a wide copy only when a library boundary admits non-exact arguments.
    pub(super) fn wide_function(
        &mut self,
        def: &StmtFunctionDef,
        key: &str,
    ) -> Result<TokenStream> {
        let sig = self.functions[key].clone();
        let params = sig.params.iter().copied().map(boundary).collect::<Vec<_>>();
        if params == sig.params {
            return Ok(TokenStream::new());
        }
        self.wide_body = true;
        self.function = Some(sig.name.clone());
        let item = self.emit_function(def, &sig, &wide_id(&sig), &params, boundary(sig.returns));
        self.wide_body = false;
        self.function = None;
        item
    }

    // Report which parameters the emitted body only borrows, and record them
    // for the callers.
    fn borrowed_parameters(&mut self, names: &[String], sig: &Signature) -> Vec<bool> {
        let borrowed = names
            .iter()
            .zip(&sig.borrowed)
            .map(|(name, &passing)| {
                let local = &self.locals[name.as_str()];
                passing
                    && local.borrowable()
                    && !self.ownership.consumes(&local.id())
                    && !self.shared.rejected()
                    && self.rejected.is_empty()
            })
            .collect::<Vec<_>>();
        if borrowed != sig.borrowed {
            let name = self.function.clone().expect("declared function");
            self.update_signature(self.module, &name, |sig| {
                for (passing, &borrowed) in sig.borrowed.iter_mut().zip(&borrowed) {
                    *passing &= borrowed;
                }
            });
        }
        borrowed
    }

    fn emit_function(
        &mut self,
        def: &StmtFunctionDef,
        sig: &Signature,
        id: &Ident,
        params: &[RustType],
        returns: RustType,
    ) -> Result<TokenStream> {
        let names = self.parameter_names(def, sig);
        // The function keeps in cells the variables that nested functions
        // capture and that may change or be unbound when they read them.
        let prefix = format!("{}.<locals>.", sig.name);
        let shared: Vec<String> = self
            .functions
            .values()
            .flat_map(|nested| &nested.captures)
            .filter(|capture| {
                capture.cell && capture.id.strip_prefix(&prefix) == Some(&capture.local)
            })
            .map(|capture| capture.local.clone())
            .collect();
        self.cells.extend(shared);
        for (index, (name, &ty)) in names.iter().zip(params).enumerate() {
            let ty = if self.cells.contains(name) && held(ty) != ty {
                self.update_signature(self.module, &sig.name, |sig| {
                    sig.params[index] = RustType::Function;
                });
                RustType::Function
            } else {
                ty
            };
            if sig.captures.get(index).is_some_and(|capture| capture.cell) {
                self.bind_cell(name, ty);
            } else {
                self.bind_parameter(name, ty);
            }
        }
        let yields = analysis::yields(def);
        self.returns = Some(if yields { RustType::None } else { returns });
        self.declared = rebinding::declared_globals(def);
        let widened = self.widen_objects(&names);
        let cells = self.share_parameters(&names);
        let mut body = self.block(&def.body)?;
        body = quote!(#(#cells)* #body);
        if !flow::always_returns(&self.model, &def.body) {
            // Falling off the end returns `None`, when the annotation allows it.
            body.extend(if yields {
                quote!(Ok(()))
            } else if let Some(none) = expr::convert((quote!(()), RustType::None), returns)
                .filter(|_| self.returns_none(def))
            {
                quote!(Ok(#none))
            } else {
                // ty can prove more paths unreachable than rustc can.
                expr::mismatch()
            });
        }
        let borrowed = self.borrowed_parameters(&names, sig);
        let args = names
            .iter()
            .zip(&borrowed)
            .zip(params)
            .map(|((name, &borrowed), ty)| {
                let local = &self.locals[name.as_str()];
                if self.widened.contains_key(name) {
                    let id = local.id();
                    quote!(#id: #ty)
                } else {
                    local.argument(borrowed)
                }
            })
            .collect::<Vec<_>>();
        let widened = widened
            .into_iter()
            .map(|(name, value)| {
                let declaration = self.locals[name.as_str()].declaration();
                quote!(let #declaration = #value;)
            })
            .collect::<Vec<_>>();
        // Other modules call a module's functions, and a library's root calls
        // its entry module's.
        let visibility =
            (self.module != 0 || self.shared.kind == Crate::Library).then(|| quote!(pub(crate)));
        let places = names
            .iter()
            .map(|name| self.locals[name.as_str()].id())
            .collect::<Vec<_>>();
        let borrowed_places = places
            .iter()
            .zip(&borrowed)
            .filter_map(|(place, &borrowed)| borrowed.then_some(place.clone()))
            .collect::<Vec<_>>();
        let mut body = self.finish_body(&places, &borrowed_places, &body)?;
        self.declared.clear();
        self.returns = None;
        if yields {
            body = suspended(&body, returns);
        }
        Ok(quote! {
            #visibility fn #id(#(#args),*) -> rt::Result<#returns> {
                #(#widened)*
                #body
            }
        })
    }

    // The names of the locals that the parameters of a function start with.
    fn parameter_names(&self, def: &StmtFunctionDef, sig: &Signature) -> Vec<String> {
        // A capture the body does not read only passes through to sibling
        // calls, so it must not shadow the body's own names.
        sig.captures
            .iter()
            .map(|capture| {
                if capture.direct {
                    capture.local.clone()
                } else {
                    inherited_key(&capture.id)
                }
            })
            .chain(
                parameters(def)
                    .skip(usize::from(self.implicit_parameter(def) == Implicit::Class))
                    .map(|param| param.name.to_string()),
            )
            .collect()
    }

    // Store each parameter that an earlier pass widened at its new type, and
    // return it with its first value.
    fn widen_objects(&mut self, names: &[String]) -> Vec<(String, TokenStream)> {
        names
            .iter()
            .filter_map(|name| {
                let widened = *self.widened.get(name)?;
                let local = self.locals.get_mut(name)?;
                let id = local.id();
                let value = expr::convert((quote!(#id), local.ty), widened)?;
                local.ty = widened;
                Some((name.clone(), value))
            })
            .collect()
    }

    // Move each parameter that a stored generator shares into its cell.
    fn share_parameters(&self, names: &[String]) -> Vec<TokenStream> {
        names
            .iter()
            .map(|name| &self.locals[name.as_str()])
            .filter(|local| local.storage == Storage::Cell)
            .map(|local| {
                let id = local.id();
                quote!(let #id = rt::Cell::new(#id);)
            })
            .collect()
    }

    // A return can widen the signature after callers have already used it.
    // Keep the runtime kind of a bool even when ty accepts it as an int.
    pub(super) fn return_value(&mut self, expr: &Expr, target: RustType) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(expr::mismatch());
        }
        // The runtime reads `None` as `NotImplemented`.
        if analysis::builtin(&self.model, expr, "NotImplemented") {
            return Ok(quote!(None));
        }
        let value = if target == RustType::Iterable {
            self.iterable(expr)?
        } else {
            self.expr(expr)?
        };
        let wide = boundary(target);
        if wide != target && target.join(value.1) != target {
            let name = self
                .function
                .clone()
                .expect("only declared functions narrow");
            self.update_signature(self.module, &name, |sig| sig.returns = wide);
            self.returns = Some(wide);
            return self.converted(value, wide, expr.start());
        }
        self.converted(value, target, expr.start())
    }

    // Widen parameter `index` of the function being emitted to hold `ty`, and
    // return its new storage. Return `None` if its boundary type cannot.
    pub(super) fn widen_parameter(&mut self, index: usize, ty: RustType) -> Option<RustType> {
        let name = self.function.clone()?;
        let sig = &self.functions[&name];
        let declared = sig.params[index];
        let wide = match sig.captures.get(index) {
            // A def passes the cell of a captured variable, which every
            // function that shares it widens.
            Some(capture) if capture.cell => held(declared.join(ty)),
            _ => held(boundary(declared)),
        };
        if wide == declared || wide.join(ty) != wide {
            return None;
        }
        self.update_signature(self.module, &name, |sig| sig.params[index] = wide);
        self.retry = true;
        Some(wide)
    }

    // Store the defaults that a def evaluates, in order, for calls to read:
    // a top-level function's in module state, a nested function's in locals.
    pub(super) fn store_defaults(&mut self, def: &StmtFunctionDef, key: &str) -> Result<()> {
        // A def the gate rejected has no signature.
        let Some(sig) = self.functions.get(key).cloned() else {
            return Ok(());
        };
        let defaults = &sig.defaults[sig.captures.len()..];
        let params = def
            .parameters
            .iter_non_variadic_params()
            .skip(usize::from(self.implicit_parameter(def) == Implicit::Class));
        for (param, fallback) in params.zip(defaults) {
            let Some(default) = &param.default else {
                continue;
            };
            let (value, ty) = match fallback {
                Some(Fallback::Stored(key)) => {
                    let value = self.expr(default)?;
                    self.global(self.module, key, value.1);
                    (key, value)
                }
                Some(Fallback::Captured(key)) => (key, self.expr(default)?),
                _ => continue,
            };
            self.bind(value, default.range(), ty.0, ty.1)?;
        }
        Ok(())
    }

    // Bind the name that a def defines, once it has evaluated its defaults.
    // Calling by Rust path must not expose a function before Python's def,
    // so module state records a def that may not run, or one in a cycle.
    pub(super) fn define(&mut self, def: &StmtFunctionDef, key: &str) -> Result<()> {
        let name = def.name.as_str();
        if let Some(sig) = self.functions.get(key).cloned() {
            self.define_value(def, sig)?;
        }
        if self.returns.is_some() {
            self.bound.insert(name.to_owned());
            return Ok(());
        }
        if self.functions.get(key).is_some_and(|sig| sig.block) {
            self.global(self.module, name, RustType::None);
        }
        self.bind_import(name);
        Ok(())
    }

    // Run a def that has decorators, as Python does: evaluate the decorator
    // expressions top to bottom, then the defaults, then make the function,
    // then call the decorators bottom to top. The last call returns the value
    // that the def's name holds.
    pub(super) fn decorated_definition(&mut self, def: &StmtFunctionDef, key: &str) -> Result<()> {
        // Only a rejected nested def is undeclared, and its rejection is reported.
        let Some(sig) = self.functions.get(key).cloned() else {
            return Ok(());
        };
        stored::check_storable(&sig, &def.name)?;
        let value = self.decorate(def, key, |scope| scope.stored_function(sig, &def.name))?;
        let ty = self.ty(def)?;
        let value = expr::checked(value, ty)?;
        self.bind(def.name.as_str(), def.name.range(), value.0, value.1)
    }

    // What the decorators of `def` make of the function that `make` returns.
    pub(super) fn decorate(
        &mut self,
        def: &StmtFunctionDef,
        key: &str,
        make: impl FnOnce(&mut Self) -> Result<TokenStream>,
    ) -> Result<TokenStream> {
        let mut callees = Vec::new();
        for decorator in decorators::running(&self.model, def) {
            let (code, ty) = self.expr(&decorator.expression)?;
            if ty != RustType::Function {
                return Err(Unsupported::error(
                    &decorator.expression,
                    "unsupported-operation",
                    "a decorator that is not a function",
                    false,
                ));
            }
            let callee = format_ident!("d{}", decorator.range().start().to_u32());
            let code = stmt::ungroup(code);
            self.push(quote!(let #callee = #code;));
            callees.push(callee);
        }
        self.store_defaults(def, key)?;
        let function = make(self)?;
        let mut value = expr::boxed((function, RustType::Function));
        for callee in callees.iter().rev() {
            value = quote!(#callee.call(&mut [#value])?);
        }
        Ok(value)
    }

    // The parameter each argument binds, in the order Python evaluates the
    // arguments, and which parameters the call gives. The first `captured`
    // parameters take no argument, and the positional arguments from the
    // first starred one on have no known parameter.
    fn bind_arguments<'c>(
        &self,
        call: &'c ExprCall,
        sig: &Signature,
        name: &str,
        captured: usize,
    ) -> Result<(Bound<'c>, Vec<bool>)> {
        let invalid = || {
            Mismatch::error(format!(
                "{}: invalid call to {name}",
                self.location(call.start())
            ))
        };
        let positions = sig.positions().max(captured);
        let variadic = sig.variadic(Kind::Variadic);
        let keywords = sig.variadic(Kind::Keywords);
        let mut bound = Vec::with_capacity(call.arguments.len());
        let leading = call.arguments.args.iter();
        for (index, arg) in (captured..).zip(leading.take_while(|arg| !arg.is_starred_expr())) {
            let index = if index < positions {
                index
            } else {
                variadic.ok_or_else(invalid)?
            };
            bound.push((index, arg));
        }
        for keyword in &call.arguments.keywords {
            let Some(arg) = &keyword.arg else {
                continue;
            };
            let index = sig.keyword(arg).or(keywords).ok_or_else(invalid)?;
            bound.push((index, &keyword.value));
        }
        let mut given = vec![false; sig.params.len()];
        given[..captured].fill(true);
        for &(index, _) in &bound {
            let again = mem::replace(&mut given[index], true);
            if again && Some(index) != variadic && Some(index) != keywords {
                return Err(invalid());
            }
        }
        // An unpacked argument can pass any parameter, which binding checks
        // when the call runs.
        if !unpacks(call)
            && given
                .iter()
                .zip(&sig.defaults)
                .zip(&sig.names)
                .any(|((given, default), name)| {
                    let collects = matches!(name, Some((_, Kind::Variadic | Kind::Keywords)));
                    !given && default.is_none() && !collects
                })
        {
            return Err(invalid());
        }
        Ok((bound, given))
    }

    // The cell of a variable a nested function captures, preferring one this
    // function only passes through. The variable may be unbound yet, so the
    // binder declares its cell where the call needs it.
    // Both functions store in it, so it takes the type that holds the values
    // of both.
    fn capture_cell(
        &mut self,
        capture: &Capture,
        ty: RustType,
        at: TextSize,
    ) -> Result<Option<Typed>> {
        let key = self.capture_key(capture);
        if !self.locals.contains_key(&key) {
            self.add_local(&key, ty);
        }
        let Some(local) = self.locals.get(&key).filter(|local| local.cell()) else {
            return Ok(None);
        };
        let cell = local.id();
        let joined = local.ty.join(ty);
        let joined = if self.wide_body {
            boundary(joined)
        } else {
            joined
        };
        let ty = self.widen(&key, TextRange::empty(at), joined)?;
        Ok(Some((quote!(#cell.clone()), ty)))
    }

    // The local that holds the value of a capture.
    fn capture_key(&self, capture: &Capture) -> String {
        let inherited = inherited_key(&capture.id);
        if self.locals.contains_key(&inherited) {
            inherited
        } else {
            capture.local.clone()
        }
    }

    // Read a value a nested function captures, preferring one this function
    // only passes through.
    pub(super) fn captured_value(&self, id: &str, local: &str) -> Option<Typed> {
        self.captured(&inherited_key(id))
            .or_else(|| self.captured(local))
    }

    // Call a first-party function, filling in defaults for missing arguments.
    pub(super) fn invoke(&mut self, call: &ExprCall, sig: Signature, name: &str) -> Result<Typed> {
        self.invoke_on(call, sig, name, &Receiver::None)
    }

    // Call a function that takes `receiver` before the arguments.
    pub(super) fn invoke_on(
        &mut self,
        call: &ExprCall,
        mut sig: Signature,
        name: &str,
        receiver: &Receiver,
    ) -> Result<Typed> {
        let captured = sig.captures.len() + usize::from(!matches!(receiver, Receiver::None));
        let binding = self.bind_arguments(call, &sig, name, captured)?;
        if unpacks(call) {
            return self.invoke_unpacking(call, sig, &binding, receiver, false);
        }
        let (bound, given) = binding;
        // Arguments that run out of parameter order go to temporaries first,
        // unless they are stable.
        let ordered = bound
            .iter()
            .filter(|(_, arg)| !self.stable(arg))
            .is_sorted_by_key(|&(index, _)| index);
        let mut temporaries = Vec::new();
        let mut arguments = self.capture_arguments(&mut sig, call.start())?;
        let mut reachable = vec![true; sig.params.len()];
        let mut sources = vec![None; sig.params.len()];
        let mut emitted = Vec::new();
        let (mut positional, mut keywords) = (Vec::new(), Vec::new());
        let mut passed = Vec::new();
        match receiver {
            Receiver::Object(object, value) => {
                let value = self.receiver(&sig, object, value.clone())?;
                emitted.push((captured - 1, *object, TokenStream::new(), value));
            }
            Receiver::This(value) => {
                arguments[captured - 1] = Some((call.start(), value.clone()));
            }
            Receiver::None | Receiver::New(_) => {}
        }
        for &(index, arg) in &bound {
            if let Some((_, Kind::Variadic | Kind::Keywords)) = sig.names[index] {
                let value = (self.collected(arg)?, RustType::Value);
                emitted.push((index, arg, TokenStream::new(), value));
                continue;
            }
            sources[index] = Some(arg);
            if analysis::unreachable(&self.model, arg.range()) {
                reachable[index] = false;
                arguments[index] = Some((arg.start(), (quote!(unreachable!()), sig.params[index])));
                continue;
            }
            let (setup, value) = self.argument(&sig, index, arg)?;
            emitted.push((index, arg, setup, value));
        }
        // A function's setup runs where the code passes it, so the arguments
        // around it go to temporaries in order too.
        // An object exists only once its arguments have run.
        let staged = !ordered
            || matches!(receiver, Receiver::New(_))
            || emitted.iter().any(|(_, _, setup, _)| !setup.is_empty());
        for (position, (index, arg, setup, mut value)) in emitted.into_iter().enumerate() {
            temporaries.push(setup);
            let kind = sig.names[index].as_ref().map(|&(_, kind)| kind);
            if staged && !self.stable(arg) {
                let temporary = match kind {
                    Some(Kind::Variadic | Kind::Keywords) => format_ident!("v{position}"),
                    _ => format_ident!("a{index}"),
                };
                let code = stmt::ungroup(value.0);
                temporaries.push(quote!(let #temporary = #code;));
                value.0 = quote!(#temporary);
            }
            if let &Receiver::New(class) = receiver {
                passed.extend(self.kept(call, class, arg, &value)?);
            }
            match kind {
                Some(Kind::Variadic) => positional.push(value.0),
                Some(Kind::Keywords) => keywords.push(keyword_item(call, arg, &value.0)),
                _ => arguments[index] = Some((arg.start(), value)),
            }
        }
        collect(&sig, call.start(), &positional, &keywords, &mut arguments);
        for (index, given) in given.iter().enumerate() {
            if !given && sig.defaults[index].is_some() {
                arguments[index] = Some((call.start(), self.fallback(&sig, index, call.start())?));
            }
        }
        if let &Receiver::New(class) = receiver {
            temporaries.push(created(class));
            temporaries.push(self.created_with(class, &passed, false));
            let (code, object) = self.built(call, class, sig, arguments, &reachable, &sources)?;
            return Ok((quote!(({ #(#temporaries)* #code })), object));
        }
        let call = self.call_copy(sig, arguments, &reachable, &sources)?;
        Ok(if temporaries.iter().all(TokenStream::is_empty) {
            call
        } else {
            let (code, ty) = call;
            (quote!(({ #(#temporaries)* #code })), ty)
        })
    }

    // The object a method call passes first, which `value` borrows when a
    // local holds it.
    fn receiver(&mut self, sig: &Signature, object: &Expr, value: Typed) -> Result<Typed> {
        if sig.borrowed[sig.captures.len()] || !object.is_name_expr() {
            Ok(value)
        } else {
            self.expr(object)
        }
    }

    // Bind the arguments to the parameters of every method in `targets`, the
    // one at `general` among them. The binding is `None` for a class that
    // fixes a `ParamSpec` to parameters that the call does not match, which the
    // object has only where its type is `Base[...]`. Return `None` where the
    // gate rejected a class that gives the methods of its bases different
    // parameters.
    fn bind_targets<'c>(
        &self,
        call: &'c ExprCall,
        targets: &[(usize, Signature)],
        name: &str,
        captured: usize,
        general: usize,
    ) -> Result<Option<Vec<Option<Binding<'c>>>>> {
        let collects = targets[general].1.variadic(Kind::Variadic).is_some();
        let mut bindings = Vec::new();
        for (position, (_, sig)) in targets.iter().enumerate() {
            match self.bind_arguments(call, sig, name, captured) {
                Ok(binding) => bindings.push(Some(binding)),
                Err(error) if !error.is::<Mismatch>() => return Err(error),
                Err(_) if self.shared.rejected() => return Ok(None),
                Err(_) if collects && position != general => bindings.push(None),
                Err(error) => return Err(error),
            }
        }
        Ok(Some(bindings))
    }

    // Call the method in `targets` for the class of `object`, which code
    // passes as the first argument when `explicit` is set.
    pub(super) fn invoke_dispatched(
        &mut self,
        call: &ExprCall,
        name: &str,
        (object, (value, class)): (&Expr, (TokenStream, &'static Class)),
        targets: &[(usize, Signature)],
        passed: Passed,
    ) -> Result<Typed> {
        let captured = usize::from(passed == Passed::Bound);
        let general = target_position(targets, class.index);
        let Some(bindings) = self.bind_targets(call, targets, name, captured, general)? else {
            return Ok((quote!(unreachable!()), targets[0].1.returns));
        };
        let mut statements = Vec::new();
        let object = if self.stable(object) {
            value
        } else {
            let value = stmt::ungroup(value);
            statements.push(quote!(let object = #value;));
            quote!(object)
        };
        if unpacks(call) {
            let (code, ty) =
                self.unpack_dispatched(call, (&object, class), targets, &bindings, passed)?;
            return Ok((quote!(({ #(#statements)* #code })), ty));
        }
        let general_bound = &bound_arguments(&bindings, general)?.0;
        let mut values = Vec::new();
        let given = usize::from(passed == Passed::Explicit);
        for (position, &(index, arg)) in general_bound.iter().enumerate().skip(given) {
            if analysis::unreachable(&self.model, arg.range()) {
                values.push((arg, false, (quote!(unreachable!()), RustType::None)));
                continue;
            }
            let sig = shared_parameter(targets, &bindings, (general, position), name)?;
            let (setup, mut value) = self.argument(&sig, index, arg)?;
            statements.push(setup);
            if !self.stable(arg) {
                let temporary = format_ident!("a{position}");
                let code = stmt::ungroup(value.0);
                statements.push(quote!(let #temporary = #code;));
                value.0 = quote!(#temporary);
            }
            values.push((arg, true, value));
        }
        let (code, ty) =
            self.dispatch(call.start(), &object, class, |scope, concrete, object| {
                let position = target_position(targets, concrete);
                let sig = targets[position].1.clone();
                let Some((bound, given)) = &bindings[position] else {
                    return Ok(refused(targets[general].1.returns));
                };
                let mut arguments = vec![None; sig.params.len()];
                let mut reachable = vec![true; sig.params.len()];
                let mut sources = vec![None; sig.params.len()];
                if passed != Passed::Unused {
                    let object = if sig.borrowed[0] {
                        object
                    } else {
                        quote!(#object.clone())
                    };
                    let object = (object, scope.program.classes.exact(concrete));
                    arguments[0] = Some((call.start(), object));
                }
                let explicit = usize::from(passed == Passed::Explicit);
                let (mut positional, mut keywords) = (Vec::new(), Vec::new());
                let indices = bound.iter().zip(general_bound).skip(explicit);
                for ((&(index, _), &(general_index, _)), (arg, runs, value)) in indices.zip(&values)
                {
                    let value = value.clone();
                    match sig.collects(index) {
                        Some(Kind::Variadic) => {
                            positional.push(expr::boxed(value));
                            continue;
                        }
                        Some(_) => {
                            keywords.push(keyword_item(call, arg, &expr::boxed(value)));
                            continue;
                        }
                        None => {}
                    }
                    let general = targets[general].1.taken(general_index);
                    let value = match runs {
                        true => override_argument(&sig, index, value, general, *arg)?,
                        false => (value.0, sig.params[index]),
                    };
                    reachable[index] = *runs;
                    sources[index] = Some(*arg);
                    arguments[index] = Some((arg.start(), value));
                }
                collect(&sig, call.start(), &positional, &keywords, &mut arguments);
                for (index, given) in given.iter().enumerate() {
                    if !given && sig.defaults[index].is_some() {
                        arguments[index] =
                            Some((call.start(), scope.fallback(&sig, index, call.start())?));
                    }
                }
                scope.call_copy(sig, arguments, &reachable, &sources)
            })?;
        Ok(if statements.iter().all(TokenStream::is_empty) {
            (code, ty)
        } else {
            (quote!(({ #(#statements)* #code })), ty)
        })
    }

    // Call the method in `targets` for the class of `object` with arguments
    // that the call unpacks, which run in the arm for that class.
    fn unpack_dispatched(
        &mut self,
        call: &ExprCall,
        (object, class): (&TokenStream, &'static Class),
        targets: &[(usize, Signature)],
        bindings: &[Option<Binding>],
        passed: Passed,
    ) -> Result<Typed> {
        if passed == Passed::Explicit {
            return Err(Unsupported::error(
                call,
                "unsupported-operation",
                "argument unpacking after an explicit object in a call that can run several methods",
                false,
            ));
        }
        let general = target_position(targets, class.index);
        let general_bound = &bound_arguments(bindings, general)?.0;
        let general = &targets[general].1;
        let collects = general.variadic(Kind::Variadic).is_some();
        self.dispatch(call.start(), object, class, |scope, concrete, object| {
            let position = target_position(targets, concrete);
            let sig = targets[position].1.clone();
            let Some(binding) = &bindings[position] else {
                return scope.refuse_unpacked(call, general, general_bound);
            };
            let receiver = if passed == Passed::Unused {
                Receiver::None
            } else {
                let object = if sig.borrowed[0] {
                    object
                } else {
                    quote!(#object.clone())
                };
                Receiver::This((object, scope.program.classes.exact(concrete)))
            };
            scope.invoke_unpacking(call, sig, binding, &receiver, collects)
        })
    }

    // Evaluate the arguments of a call that the method of the object's class
    // does not take, and raise `TypeError`. `bound` binds them to `sig`, the
    // method that ty checks the call against.
    fn refuse_unpacked(
        &mut self,
        call: &ExprCall,
        sig: &Signature,
        bound: &Bound,
    ) -> Result<Typed> {
        let function = classes::original(&sig.name);
        let mut statements = Vec::new();
        for step in steps(call, sig, bound) {
            if let Step::Pass(_, arg) = step {
                let (code, _) = self.expr(arg)?;
                statements.push(quote!(let _ = #code;));
            } else {
                statements.extend(self.gather(step, &mut Items::default())?);
            }
        }
        let (error, ty) = refused(sig.returns);
        Ok((
            quote!(({
                let mut rest = rt::arguments::Arguments::new(#function);
                #(#statements)*
                #error
            })),
            ty,
        ))
    }

    // A copy of the argument `arg` for the `args` of a new object of `class`,
    // if it is an exception that keeps the argument.
    fn kept(
        &mut self,
        call: &ExprCall,
        class: usize,
        arg: &Expr,
        (value, ty): &Typed,
    ) -> Result<Option<TokenStream>> {
        let mut positional = call.arguments.args.iter();
        if self.classes.exceptions(class).is_empty()
            || !positional.any(|other| other.range() == arg.range())
        {
            return Ok(None);
        }
        Ok(Some(if self.stable(arg) {
            self.boxed(arg)?
        } else {
            expr::boxed((quote!(#value.clone()), *ty))
        }))
    }

    // Pass the object of `class` that `created` holds to its `__init__`,
    // `sig`, before `arguments`.
    fn built(
        &mut self,
        call: &ExprCall,
        class: usize,
        sig: Signature,
        mut arguments: Vec<Option<(TextSize, Typed)>>,
        reachable: &[bool],
        sources: &[Option<&Expr>],
    ) -> Result<Typed> {
        let object = self.program.classes.exact(class);
        let first = sig.captures.len();
        let passed = if sig.borrowed[first] {
            quote!(object)
        } else {
            quote!(object.clone())
        };
        arguments[first] = Some((call.start(), (passed, object)));
        let (code, _) = self.call_copy(sig, arguments, reachable, sources)?;
        Ok((quote!(#code; object), object))
    }

    // Evaluate the argument for parameter `index`, after the statements
    // that must run first.
    fn argument(
        &mut self,
        sig: &Signature,
        index: usize,
        arg: &Expr,
    ) -> Result<(TokenStream, Typed)> {
        Ok(match sig.params[index] {
            RustType::Callable(callable) => {
                let (setup, function) = self.function_argument(arg, callable)?;
                (setup, (function, sig.params[index]))
            }
            RustType::Iterable => (TokenStream::new(), self.iterable(arg)?),
            RustType::Function if self.builtin_function(arg) => {
                (TokenStream::new(), self.expr(arg)?)
            }
            // Classes, `range` objects and dict views have no representation,
            // and ty passes one only to a type variable.
            _ if self.ty(arg).is_err() => return Err(unrepresented(arg)),
            _ if sig.borrowed[index] => (TokenStream::new(), self.borrowed(arg)?),
            _ => (TokenStream::new(), self.expr(arg)?),
        })
    }

    // Evaluate an argument that the call collects or binds as a tagged value.
    fn collected(&mut self, arg: &Expr) -> Result<TokenStream> {
        if !analysis::unreachable(&self.model, arg.range())
            && matches!(
                self.ty(arg),
                Err(_) | Ok(RustType::Generator | RustType::Iterable)
            )
        {
            return Err(Unsupported::error(
                arg,
                "unsupported-operation",
                "passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument",
                true,
            ));
        }
        self.boxed(arg)
    }

    // Evaluate a value for an `Iterable` parameter or return. A `range` and
    // a dict view have no representation of their own, so they become
    // iterables where the code passes or returns them.
    pub(super) fn iterable(&mut self, arg: &Expr) -> Result<Typed> {
        if let Expr::Call(call) = arg
            && analysis::builtin(&self.model, &call.func, "range")
        {
            let range = self.range(call)?;
            return Ok((quote!(rt::Iterable::from(#range)), RustType::Iterable));
        }
        if let Expr::Call(_) = arg
            && let Some((_, dict, view)) = self.dict_view(arg)?
        {
            let view = format_ident!("{view}");
            let iterable = quote!(rt::Iterable::view(#dict.clone(), rt::View::#view));
            return Ok((iterable, RustType::Iterable));
        }
        self.expr(arg)
    }

    // Call a first-party function with starred arguments or `**` unpacking.
    // The arguments run in order, and the ones the source does not match to
    // a parameter merge in the order of `steps`. They bind when the call
    // runs. With `overrides`, the method can belong to a class
    // that the object does not have, whose parameters take other types.
    fn invoke_unpacking(
        &mut self,
        call: &ExprCall,
        mut sig: Signature,
        (bound, given): &Binding,
        receiver: &Receiver,
        overrides: bool,
    ) -> Result<Typed> {
        let mut statements = Vec::new();
        let mut arguments = self.capture_arguments(&mut sig, call.start())?;
        let captured = sig.captures.len() + usize::from(!matches!(receiver, Receiver::None));
        if let Receiver::This(value) = receiver {
            arguments[captured - 1] = Some((call.start(), value.clone()));
        }
        if let Receiver::Object(object, value) = receiver {
            let mut value = self.receiver(&sig, object, value.clone())?;
            if !self.stable(object) {
                let code = stmt::ungroup(value.0);
                statements.push(quote!(let receiver = #code;));
                value.0 = quote!(receiver);
            }
            arguments[captured - 1] = Some((object.start(), value));
        }
        let mut reachable = vec![true; sig.params.len()];
        let mut sources = vec![None; sig.params.len()];
        let qualname = classes::original(&sig.name);
        let function = format!("{}.{qualname}()", self.program.modules[sig.module].name);
        statements.push(quote!(let mut rest = rt::arguments::Arguments::new(#function);));
        let mut items = Items::default();
        let mut passed = Vec::new();
        for step in steps(call, &sig, bound) {
            let Step::Pass(index, arg) = step else {
                statements.extend(self.gather(step, &mut items)?);
                continue;
            };
            sources[index] = Some(arg);
            if analysis::unreachable(&self.model, arg.range()) {
                reachable[index] = false;
                let value = (quote!(unreachable!()), sig.params[index]);
                arguments[index] = Some((arg.start(), value));
                continue;
            }
            let (setup, mut value) = self.argument(&sig, index, arg)?;
            statements.push(setup);
            if !self.stable(arg) {
                let temporary = format_ident!("a{index}");
                let code = stmt::ungroup(value.0);
                statements.push(quote!(let #temporary = #code;));
                value.0 = quote!(#temporary);
            }
            if let &Receiver::New(class) = receiver {
                passed.extend(self.kept(call, class, arg, &value)?);
            }
            if overrides {
                value = expr::specialized(value, RustType::Value, sig.params[index]);
            }
            arguments[index] = Some((arg.start(), value));
        }
        if overrides {
            items = Items::default();
        }
        // The object exists even when its `__init__` cannot take the arguments.
        if let &Receiver::New(class) = receiver {
            statements.push(created(class));
            statements.push(self.created_with(class, &passed, true));
        }
        statements.push(bind_unpacked(call, &sig, bound, given, captured));
        for index in captured..sig.params.len() {
            if arguments[index].is_some() {
                continue;
            }
            let slot = index - sig.captures.len() + usize::from(sig.class_parameter.is_some());
            let slot = Literal::usize_unsuffixed(slot);
            let item = match &sig.names[index] {
                Some((_, Kind::PositionalOnly)) => items.positional,
                Some((_, Kind::KeywordOnly)) => items.keyword,
                Some((_, Kind::Positional)) => join(items.positional, items.keyword),
                _ => None,
            };
            let value = if sig.defaults[index].is_some() {
                self.unpacked_or_default(call, &sig, index, &slot, item)?
            } else {
                unpacked(call, quote!(bound.required(#slot)), sig.params[index], item)?
            };
            arguments[index] = Some((call.start(), value));
        }
        let (code, ty) = if let &Receiver::New(class) = receiver {
            self.built(call, class, sig, arguments, &reachable, &sources)?
        } else {
            self.call_copy(sig, arguments, &reachable, &sources)?
        };
        Ok((quote!(({ #(#statements)* #code })), ty))
    }

    // Evaluate the arguments of a call to `name`, which takes none after the
    // first `leading`, and check that the ones it unpacks are empty. Return
    // `None` for a call that names an argument, which ty reports.
    pub(super) fn pass_nothing(
        &mut self,
        call: &ExprCall,
        name: &str,
        leading: usize,
    ) -> Result<Option<TokenStream>> {
        let args = call.arguments.args.iter().skip(leading);
        let keywords = call.arguments.keywords.iter();
        let delayed = delayed(call);
        let mut steps = Vec::new();
        for arg in args {
            let Expr::Starred(starred) = arg else {
                return Ok(None);
            };
            steps.push(if delayed.is_some() {
                Step::Iterate(starred)
            } else {
                Step::Extend(starred)
            });
        }
        for keyword in keywords {
            if keyword.arg.is_some() {
                return Ok(None);
            }
            steps.push(Step::Unpack(&keyword.value));
        }
        steps.extend(delayed.map(|_| Step::Expand));
        let mut statements = Vec::new();
        for step in steps {
            statements.extend(self.gather(step, &mut Items::default())?);
        }
        let function = format!("{name}()");
        Ok(Some(quote!({
            let mut rest = rt::arguments::Arguments::new(#function);
            #(#statements)*
            rest.bind(#name, &[], &[], 0)?;
        })))
    }

    // Collect the arguments of a step that no parameter takes yet, which
    // `items` records the types of.
    fn gather(&mut self, step: Step, items: &mut Items) -> Result<Vec<TokenStream>> {
        let held = |arg: &Expr| format_ident!("v{}", arg.start().to_u32());
        let statement = match step {
            Step::Pass(..) => bail!("a passed argument has a parameter"),
            Step::Push(arg) => {
                let value = self.collected(arg)?;
                items.positional(self.ty(arg)?);
                quote!(rest.push(#value);)
            }
            Step::Extend(starred) => {
                if let Some(item) = self.starred_item(&starred.value)? {
                    items.positional(item);
                }
                let iterable = self.starred(starred)?;
                quote!(rest.extend(#iterable)?;)
            }
            Step::Iterate(starred) => {
                if let Some(item) = self.starred_item(&starred.value)? {
                    items.positional(item);
                }
                let iterable = self.starred(starred)?;
                quote!(let starred = #iterable;)
            }
            Step::Expand => quote!(rest.extend(starred)?;),
            Step::Hold(arg) => {
                let value = self.collected(arg)?;
                items.keyword(self.ty(arg)?);
                let temporary = held(arg);
                quote!(let #temporary = #value;)
            }
            Step::Named(named) => {
                let merged = named.into_iter().map(|(name, arg)| {
                    if let Some(temporary) = arg.map(held) {
                        quote!(rest.keyword(#name, #temporary)?;)
                    } else {
                        quote!(rest.named(&[#name])?;)
                    }
                });
                return Ok(merged.collect());
            }
            Step::Unpack(mapping) => {
                let code = self.string_mapping(mapping)?;
                // ty checks the values of `P.kwargs` one by one.
                let forwarded = mapping
                    .inferred_type(&self.model)
                    .is_some_and(|ty| rust_type::is_param_spec_attribute(self.model.db(), ty));
                if !forwarded {
                    items.keyword(self.mutable_item_type(mapping, RustType::Dict)?);
                }
                quote!(rest.unpack(&#code)?;)
            }
        };
        Ok(vec![statement])
    }

    // Borrow the dict that `**` unpacks. CPython checks its keys only once the
    // call runs.
    pub(super) fn string_mapping(&mut self, mapping: &Expr) -> Result<TokenStream> {
        let (code, ty) = self.borrowed(mapping)?;
        if ty != RustType::Dict {
            bail!(
                "{}: `**` mapping is not a dict",
                self.location(mapping.start())
            );
        }
        if !matches!(self.dict_key_type(mapping), Ok(RustType::String)) {
            return Err(Unsupported::error(
                mapping,
                "unsupported-operation",
                "`**` unpacking a mapping whose keys are not proven to be `str`",
                false,
            ));
        }
        Ok(code)
    }

    // The type of the items that a starred argument passes, or `None` for a
    // tuple, whose items ty checks one by one, and for an object, whose methods
    // return items of the type that ty checks.
    fn starred_item(&self, iterable: &Expr) -> Result<Option<RustType>> {
        let class = match self.ty(iterable)? {
            RustType::Tuple | RustType::Object(_) => return Ok(None),
            RustType::String => return Ok(Some(RustType::String)),
            RustType::Bytes => return Ok(Some(RustType::Int)),
            RustType::List => KnownClass::List,
            RustType::Dict => KnownClass::Dict,
            RustType::Set => KnownClass::Set,
            RustType::FrozenSet => KnownClass::FrozenSet,
            _ => return Ok(Some(RustType::Value)),
        };
        self.type_argument(iterable, class, 0).map(Some)
    }

    // The value that binding gives parameter `index` in `slot`, or else its
    // default.
    fn unpacked_or_default(
        &mut self,
        call: &ExprCall,
        sig: &Signature,
        index: usize,
        slot: &Literal,
        item: Option<RustType>,
    ) -> Result<Typed> {
        let default = self.fallback(sig, index, call.start())?;
        let unpacked = unpacked(call, quote!(value), sig.params[index], item)?;
        // An iterable takes every default, but joins no other type.
        let ty = match unpacked.1 {
            RustType::Iterable => RustType::Iterable,
            found => found.join(default.1),
        };
        let unpacked = self.converted(unpacked, ty, call.start())?;
        let default = self.converted(default, ty, call.start())?;
        Ok((
            quote!(match bound.take(#slot) { Some(value) => #unpacked, None => #default }),
            ty,
        ))
    }

    // The arguments of a call to `sig` with only its captures filled in.
    pub(super) fn capture_arguments(
        &mut self,
        sig: &mut Signature,
        at: TextSize,
    ) -> Result<Vec<Option<(TextSize, Typed)>>> {
        let mut arguments = vec![None; sig.params.len()];
        for (index, capture) in sig.captures.iter().enumerate() {
            let mut value = if capture.cell {
                self.capture_cell(capture, sig.params[index], at)?
            } else {
                self.captured_value(&capture.id, &capture.local)
            }
            .ok_or_else(|| anyhow!("{}: unbound capture {}", self.location(at), capture.id))?;
            let outlives = self.generating > 0 || sig.params[index] == RustType::Function;
            if outlives && held(value.1) != value.1 {
                let key = self.capture_key(capture);
                value.1 = self.widen(&key, TextRange::empty(at), RustType::Function)?;
            }
            // ty types a capture as narrowed where the def runs, so a later
            // call can pass a wider value. A wide value from a wide body goes
            // to the callee's wide copy instead.
            let ty = sig.params[index];
            let joined = ty.join(value.1);
            let wide = self.wide_body && boundary(ty).join(value.1) == boundary(ty);
            if joined != ty && !wide {
                self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = joined);
                sig.params[index] = joined;
            }
            arguments[index] = Some((at, value));
        }
        Ok(arguments)
    }

    // Call the copy of `sig` that takes `arguments`, one for each parameter.
    // `sources` holds the expression of each argument that has one.
    pub(super) fn call_copy(
        &mut self,
        mut sig: Signature,
        arguments: Vec<Option<(TextSize, Typed)>>,
        reachable: &[bool],
        sources: &[Option<&Expr>],
    ) -> Result<Typed> {
        // Choose a copy before converting any argument. A later argument
        // can require the wide copy, which takes every parameter wide.
        let mut wide = false;
        for (index, argument) in arguments.iter().enumerate() {
            let (Some((_, (_, found))), true) = (argument, reachable[index]) else {
                continue;
            };
            let ty = sig.params[index];
            if *found == RustType::Function && held(ty) != ty {
                self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = *found);
                sig.params[index] = *found;
                continue;
            }
            let target = boundary(ty);
            if target != ty && ty.join(*found) != ty {
                if self.wide_body {
                    wide = true;
                } else {
                    self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = target);
                    sig.params[index] = target;
                }
            }
        }
        if wide {
            // Wide library calls must not change the exact signature, even
            // for recursive calls or helpers emitted earlier in another module.
            if !sig.needs_wide {
                self.update_signature(sig.module, &sig.name, |sig| sig.needs_wide = true);
            }
            for ty in &mut sig.params {
                *ty = boundary(*ty);
            }
            sig.returns = boundary(sig.returns);
        }
        let mut values = Vec::with_capacity(sig.params.len());
        for (index, (argument, &ty)) in arguments.into_iter().zip(&sig.params).enumerate() {
            let (at, value) = argument.expect("every parameter has an argument or a default");
            let value = match sources.get(index).copied().flatten() {
                Some(arg @ Expr::Name(name))
                    if sig.borrowed[index] && value.1 != ty && self.stored(name).is_some() =>
                {
                    self.expr(arg)?
                }
                _ => value,
            };
            let value = self.converted(value, ty, at)?;
            values.push(if sig.borrowed[index] {
                quote!(&#value)
            } else {
                value
            });
        }
        let id = sig.path(self.shared, self.module, wide);
        Ok((quote!(#id(#(#values),*)?), sig.returns))
    }

    // The default a call passes for parameter `index`, which it gives no
    // argument.
    pub(super) fn fallback(
        &mut self,
        sig: &Signature,
        index: usize,
        at: TextSize,
    ) -> Result<Typed> {
        Ok(match &sig.defaults[index] {
            Some(Fallback::Stored(key)) => {
                let (path, storage) = self.global(sig.module, key, sig.params[index]);
                (quote!(rt::Global::get(&#path)), storage)
            }
            Some(Fallback::Constant(value)) => value.clone(),
            Some(Fallback::Captured(key)) => self
                .captured_value(key, key)
                .ok_or_else(|| anyhow!("{}: unbound default {key}", self.location(at)))?,
            None => {
                return Err(Mismatch::error(format!(
                    "{}: missing argument",
                    self.location(at)
                )));
            }
        })
    }

    // Keep local calls and calls from other modules on the same signature.
    pub(super) fn update_signature(
        &mut self,
        module: usize,
        name: &str,
        update: impl Fn(&mut Signature),
    ) {
        if module == self.module {
            update(self.functions.get_mut(name).expect("declared function"));
        }
        update(
            self.shared.signatures[module]
                .get_mut(name)
                .expect("declared function"),
        );
        self.shared.retry = true;
    }
}

// What a call passes before its arguments.
pub(super) enum Receiver<'e> {
    None,
    // The object whose method the code calls, with its value.
    Object(&'e Expr, Typed),
    // The object that the method being emitted runs for.
    This(Typed),
    // A new object of this class, which `__init__` receives.
    New(usize),
}

// How a call that depends on the class of an object passes the object.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Passed {
    // `object.method()` passes it before the arguments.
    Bound,
    // `Class.method(object)` passes it as the first argument.
    Explicit,
    // A static or class method does not receive it.
    Unused,
}

fn created(class: usize) -> TokenStream {
    let new = classes::new(class);
    quote!(let object = #new;)
}

// Raise the `TypeError` of a call whose arguments do not fit, in place of a
// result of type `ty`.
fn refused(ty: RustType) -> Typed {
    (quote!(Err::<#ty, _>(rt::Exception::MISMATCH)?), ty)
}

fn target_position(targets: &[(usize, Signature)], class: usize) -> usize {
    let position = targets.iter().position(|(target, _)| *target == class);
    position.expect("every class of the object has a target")
}

fn bound_arguments<'a, 'c>(
    bindings: &'a [Option<Binding<'c>>],
    general: usize,
) -> Result<&'a Binding<'c>> {
    bindings[general]
        .as_ref()
        .ok_or_else(|| anyhow!("a call does not match its own method"))
}

// The signature that evaluates the argument at `position` for every method in
// `targets`.
fn shared_parameter(
    targets: &[(usize, Signature)],
    bindings: &[Option<Binding>],
    (general, position): (usize, usize),
    name: &str,
) -> Result<Signature> {
    let (index, arg) = bound_arguments(bindings, general)?.0[position];
    let params = || {
        let targets = targets.iter().zip(bindings);
        targets.filter_map(|((_, sig), binding)| {
            let index = binding.as_ref()?.0[position].0;
            let borrowed = sig.collects(index).is_none() && sig.borrowed[index];
            Some((sig.taken(index), borrowed))
        })
    };
    let mut sig = targets[general].1.clone();
    sig.borrowed[index] = params().all(|(_, borrowed)| borrowed);
    let first = params().next().map_or(RustType::Value, |(ty, _)| ty);
    sig.params[index] = first;
    let special = |ty| matches!(ty, RustType::Callable(_) | RustType::Iterable);
    if params().any(|(ty, _)| ty != first && (special(ty) || special(first))) {
        return Err(Unsupported::error(
            arg,
            "unsupported-operation",
            format!("argument that methods named `{name}` take as different types"),
            false,
        ));
    }
    Ok(sig)
}

// Report whether a call unpacks an iterable or a mapping.
pub(super) fn unpacks(call: &ExprCall) -> bool {
    call.arguments.args.iter().any(Expr::is_starred_expr)
        || call
            .arguments
            .keywords
            .iter()
            .any(|keyword| keyword.arg.is_none())
}

/// The kind of the parameter at `index` among those that are not variadic.
fn kind(parameters: &Parameters, index: usize) -> Kind {
    if index < parameters.posonlyargs.len() {
        Kind::PositionalOnly
    } else if index < parameters.posonlyargs.len() + parameters.args.len() {
        Kind::Positional
    } else {
        Kind::KeywordOnly
    }
}

// Bind the arguments that the source does not match to a parameter. `given`
// tells which parameters the call passes, the first `captured` of them
// before its arguments.
fn bind_unpacked(
    call: &ExprCall,
    sig: &Signature,
    bound: &Bound,
    given: &[bool],
    captured: usize,
) -> TokenStream {
    let class = sig.class_parameter.as_ref();
    let first = sig.captures.len();
    let named = sig.names[first..]
        .iter()
        .map(|name| name.as_ref().expect("only captures are unnamed"));
    let defaults = sig.defaults[first..].iter().map(Option::as_ref);
    let parameters = class
        .map(|class| (class, None))
        .into_iter()
        .chain(named.clone().zip(defaults))
        .map(|((name, kind), default)| bound_parameter(name, *kind, default.is_some()));
    let passed = class.map(|_| true).into_iter().chain(
        named
            .zip(&given[first..])
            .map(|((_, kind), &given)| given && !matches!(kind, Kind::Variadic | Kind::Keywords)),
    );
    let leading = bound
        .iter()
        .take(leading(call))
        .filter(|&&(index, _)| index < sig.positions())
        .count()
        + (captured - first)
        + usize::from(class.is_some());
    let leading = Literal::usize_unsuffixed(leading);
    let qualname = classes::original(&sig.name);
    quote! {
        let mut bound =
            rest.bind(#qualname, &[#(#parameters),*], &[#(#passed),*], #leading)?;
    }
}

// Describe a parameter to the runtime, which binds arguments to it.
pub(super) fn bound_parameter(name: &str, kind: Kind, default: bool) -> TokenStream {
    let (kind, collects) = match kind {
        Kind::PositionalOnly => (quote!(PositionalOnly), false),
        Kind::Positional => (quote!(Positional), false),
        Kind::KeywordOnly => (quote!(KeywordOnly), false),
        Kind::Variadic => (quote!(Variadic), true),
        Kind::Keywords => (quote!(Keywords), true),
    };
    let required = !default && !collects;
    quote!(rt::arguments::Parameter::new(#name, rt::arguments::Kind::#kind, #required))
}

// The number of positional arguments before the first starred one.
fn leading(call: &ExprCall) -> usize {
    let args = &call.arguments.args;
    args.iter()
        .position(Expr::is_starred_expr)
        .unwrap_or(args.len())
}

// The name of the keyword argument with the value `arg`.
fn keyword_name<'c>(call: &'c ExprCall, arg: &Expr) -> &'c str {
    call.arguments
        .keywords
        .iter()
        .find(|keyword| keyword.value.range() == arg.range())
        .and_then(|keyword| keyword.arg.as_deref())
        .expect("a named keyword passes the argument")
}

// The item that a keyword argument adds to `**kwargs`.
fn keyword_item(call: &ExprCall, arg: &Expr, value: &TokenStream) -> TokenStream {
    let name = keyword_name(call, arg);
    quote!((Value::Str(#name.to_owned()), #value))
}

// Convert an argument to the parameter at `index` of an override, `sig`, where
// the overridden method takes `general`. ty lets an argument be wider than a
// parameter typed `Self`, which this rejects. An object never has a class
// whose type variables do not fit, so those need no check.
pub(super) fn override_argument(
    sig: &Signature,
    index: usize,
    value: Typed,
    general: RustType,
    at: &impl Ranged,
) -> Result<Typed> {
    let target = sig.params[index];
    if general != RustType::Value && expr::casts(value.1, target) {
        return Err(Unsupported::error(
            at,
            "unsupported-operation",
            format!(
                "code that can call `{}` with a type that it does not accept",
                classes::original(&sig.name)
            ),
            false,
        ));
    }
    Ok(expr::specialized(value, general, target))
}

// Pass `positional` and `keywords` to the parameters of `sig` that collect
// the arguments which no other parameter takes.
fn collect(
    sig: &Signature,
    at: TextSize,
    positional: &[TokenStream],
    keywords: &[TokenStream],
    arguments: &mut [Option<(TextSize, Typed)>],
) {
    if let Some(index) = sig.variadic(Kind::Variadic) {
        let tuple = quote!(PyTuple::new(vec![#(#positional),*]));
        arguments[index] = Some((at, (tuple, RustType::Tuple)));
    }
    if let Some(index) = sig.variadic(Kind::Keywords) {
        let dict = quote!(PyDict::from_pairs(vec![#(#keywords),*])?);
        arguments[index] = Some((at, (dict, RustType::Dict)));
    }
}

// The types of the unpacked values that a call passes by position and by
// name, or `None` where ty proves the type of each value.
#[derive(Default)]
struct Items {
    positional: Option<RustType>,
    keyword: Option<RustType>,
}

impl Items {
    fn positional(&mut self, ty: RustType) {
        self.positional = join(self.positional, Some(ty));
    }

    fn keyword(&mut self, ty: RustType) {
        self.keyword = join(self.keyword, Some(ty));
    }
}

fn join(a: Option<RustType>, b: Option<RustType>) -> Option<RustType> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.join(b)),
        (a, b) => a.or(b),
    }
}

// Read `value`, one of the unpacked values with the type `item`, as `target`.
fn unpacked(
    call: &ExprCall,
    value: TokenStream,
    target: RustType,
    item: Option<RustType>,
) -> Result<Typed> {
    let target = held(target);
    match item {
        Some(item) => Consumption::Typed.project(call, value, target, item),
        None => expr::unbox(value, target),
    }
}

// A step of a call that unpacks arguments.
enum Step<'c> {
    // Pass an argument to the parameter at an index.
    Pass(usize, &'c Expr),
    // Add a positional argument with no known parameter.
    Push(&'c Expr),
    // Add the items of a starred argument.
    Extend(&'c ExprStarred),
    // Evaluate the starred argument that `delayed` returns.
    Iterate(&'c ExprStarred),
    // Add the items of that argument.
    Expand,
    // Evaluate a keyword argument for `**kwargs`.
    Hold(&'c Expr),
    // Merge the names of a run of keyword arguments, with the values that
    // `**kwargs` receives.
    Named(Vec<(&'c str, Option<&'c Expr>)>),
    // Merge the entries of a mapping.
    Unpack(&'c Expr),
}

// The starred argument whose items `CPython` reads only when the call runs,
// after it evaluates the keywords: one that is the only positional argument.
pub(super) fn delayed(call: &ExprCall) -> Option<&ExprStarred> {
    match &*call.arguments.args {
        [Expr::Starred(starred)] if !call.arguments.keywords.is_empty() => Some(starred),
        _ => None,
    }
}

// The steps of a call that unpacks arguments, in the order `CPython` takes
// them: the positional arguments, then the keywords, merging each run of
// named keywords when a mapping or the end follows it, then the items of a
// `delayed` argument.
fn steps<'c>(call: &'c ExprCall, sig: &Signature, bound: &Bound<'c>) -> Vec<Step<'c>> {
    let leading = leading(call);
    let delayed = delayed(call);
    let mut steps: Vec<Step> = bound[..leading]
        .iter()
        .map(|&(index, arg)| match sig.names[index] {
            Some((_, Kind::Variadic)) => Step::Push(arg),
            _ => Step::Pass(index, arg),
        })
        .chain(call.arguments.args[leading..].iter().map(|arg| match arg {
            Expr::Starred(starred) if delayed.is_some() => Step::Iterate(starred),
            Expr::Starred(starred) => Step::Extend(starred),
            _ => Step::Push(arg),
        }))
        .collect();
    let mut named = Vec::new();
    let mut keywords = bound[leading..].iter();
    for keyword in &call.arguments.keywords {
        if let Some(name) = &keyword.arg {
            let &(index, arg) = keywords.next().expect("each named keyword is bound");
            let held = matches!(sig.names[index], Some((_, Kind::Keywords)));
            steps.push(if held {
                Step::Hold(arg)
            } else {
                Step::Pass(index, arg)
            });
            named.push((name.as_str(), held.then_some(arg)));
        } else {
            steps.push(Step::Named(mem::take(&mut named)));
            steps.push(Step::Unpack(&keyword.value));
        }
    }
    steps.push(Step::Named(named));
    steps.extend(delayed.map(|_| Step::Expand));
    steps
}

// The parameters of `def` in the order of its signature: those that take
// one argument each, then `*args` and `**kwargs`.
pub(super) fn parameters(def: &StmtFunctionDef) -> impl Iterator<Item = &Parameter> {
    let parameters = &def.parameters;
    parameters
        .iter_non_variadic_params()
        .map(|param| &param.parameter)
        .chain(parameters.vararg.as_deref())
        .chain(parameters.kwarg.as_deref())
}

// Arguments with the index of the parameter each binds.
type Bound<'c> = Vec<(usize, &'c Expr)>;

// The arguments that bind, and whether each parameter got one.
type Binding<'c> = (Bound<'c>, Vec<bool>);

// The functions defined in the scope of `def`.
pub(super) fn nested_functions<'a>(
    model: &SemanticModel,
    def: &'a StmtFunctionDef,
) -> Vec<&'a StmtFunctionDef> {
    analysis::scope_functions(model, &def.body)
}

// The key of a function defined in the function with key `outer`, which no
// Python name can spell.
pub(super) fn nested_key(outer: &str, name: &str) -> String {
    format!("{outer}.<locals>.{name}")
}

// Report whether `def` is a statement of `body` rather than of a block in it.
fn direct(body: &[Stmt], def: &StmtFunctionDef) -> bool {
    body.iter().any(|stmt| {
        stmt.as_function_def_stmt()
            .is_some_and(|found| ptr::eq(found, def))
    })
}

// The local under which a function binds a capture it only passes on, which
// no Python name can spell.
fn inherited_key(id: &str) -> String {
    format!("the capture `{id}`")
}

// The module state or local that holds the default a def evaluated for a
// parameter, under a name that no Python name can spell.
fn default_key(key: &str, param: &str) -> String {
    format!("the default of `{param}` in `{key}`")
}

pub(super) fn wide_id(sig: &Signature) -> Ident {
    format_ident!("f{}_wide", sig.index)
}

// Reject the value that `at` passes for a type variable.
pub(super) fn unrepresented(at: &impl Ranged) -> anyhow::Error {
    Unsupported::error(
        at,
        "unsupported-operation",
        "type variable or `object` that stands for a class, a generator, a `range` or a dict view",
        false,
    )
}

// Make the body of a function that yields the generator that a call returns.
fn suspended(body: &TokenStream, returns: RustType) -> TokenStream {
    let generator = quote!(rt::Generator::suspended(move |yields| async move { #body }));
    if returns == RustType::Iterable {
        quote!(Ok(rt::Iterable::from(#generator)))
    } else {
        quote!(Ok(#generator))
    }
}
