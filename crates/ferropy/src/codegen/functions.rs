//! Collect signatures before bodies so recursive calls resolve.

use std::{mem, ptr, slice};

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    AnyParameterRef, Expr, ExprCall, ExprStarred, Operator, Parameter, Parameters, Stmt,
    StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{
    HasType, SemanticModel,
    types::{KnownClass, Type},
};

use super::{
    Crate, Emitter, Signature, Unsupported,
    expr::{self, Typed},
    projection::Consumption,
    scope::Storage,
    state::{Capture, Fallback, Kind},
    stmt,
};
use crate::analysis::{self, closure, flow, rebinding};
use crate::exports;
use crate::rust_type::RustType;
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

// Report whether running a top-level statement cannot call any function.
// An imported module cannot reach this one, for the reasons `finals::inert`
// gives. A def runs its decorators and defaults, and before Python 3.14 its
// annotations and those of annotated assignments, while a subscript target
// can call a function even with a literal value.
fn call_free(model: &SemanticModel, stmt: &Stmt, marker: bool) -> bool {
    match stmt {
        _ if analysis::type_variable(model, stmt).is_some() => true,
        Stmt::FunctionDef(def) => {
            (def.decorator_list.is_empty() || marker)
                && def
                    .parameters
                    .iter_non_variadic_params()
                    .filter_map(|param| param.default.as_deref())
                    .all(plain_value)
                && def
                    .parameters
                    .iter()
                    .filter_map(AnyParameterRef::annotation)
                    .chain(def.returns.as_deref())
                    .all(plain_annotation)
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

// Report whether an expression holds only literals, names and displays of
// them. Reading a name raises at worst and calls no function, and the
// value a name holds is a builtin object, whose hash runs no user code.
fn plain_value(expr: &Expr) -> bool {
    CallFree::check(expr, Reads::Names)
}

// Report whether an annotation names types with only names, attributes,
// subscripts, `|` unions and literals. Their hooks, such as
// `__class_getitem__` or a metaclass operator, cannot call this module's
// functions: the gate rejects class definitions, so only imported classes
// define them, and an imported module cannot reach this one.
fn plain_annotation(expr: &Expr) -> bool {
    CallFree::check(expr, Reads::Annotation)
}

// What an expression may read besides literals and displays.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    None,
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

impl Emitter<'_, '_> {
    pub(super) fn declare_all(&mut self, suite: &[&Stmt]) -> Result<()> {
        let mut last_effect = TextSize::default();
        for &stmt in suite {
            let marker = matches!(stmt, Stmt::FunctionDef(def) if exports::marked(self.program, self.module, def));
            if !call_free(&self.model, stmt, marker) {
                last_effect = stmt.end();
            }
            let body = slice::from_ref(stmt);
            for def in analysis::scope_functions(&self.model, body) {
                let key = def.name.to_string();
                let declared =
                    self.declare(def, key.clone(), None, !direct(body, def), last_effect);
                if self.undeclared(def, declared)? {
                    self.declare_nested(&mut vec![(def, key)])?;
                }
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

    // Declare a function under `key`. A nested function has captures, and
    // keeps the defaults its def evaluates in locals that it captures too.
    fn declare(
        &mut self,
        def: &StmtFunctionDef,
        key: String,
        captures: Option<Vec<(Capture, RustType)>>,
        block: bool,
        last_effect: TextSize,
    ) -> Result<()> {
        let args = &def.parameters;
        if def.is_async
            || (!def.decorator_list.is_empty() && !exports::marked(self.program, self.module, def))
        {
            bail!(
                "{}: unsupported function signature",
                self.location(def.start())
            );
        }
        let nested = captures.is_some();
        let mut captures = captures.unwrap_or_default();
        let mut params = Vec::new();
        let mut names = Vec::new();
        let mut defaults = Vec::new();
        for (index, param) in args.iter_non_variadic_params().enumerate() {
            let annotation = param.parameter.annotation.as_deref().ok_or_else(|| {
                anyhow!("{}: unannotated parameter", self.location(param.start()))
            })?;
            // Start with the annotation's representation. Only an `int`
            // (possibly optional) can widen when a caller supplies a `bool`.
            let mut ty = self.annotation(annotation)?;
            let default = match param.default.as_deref() {
                Some(default) if syntax::constant(default) => {
                    let value = self.expr(default)?;
                    if ty.join(value.1) != ty {
                        ty = boundary(ty);
                    }
                    self.converted(value.clone(), ty, default.start())?;
                    Some(Fallback::Constant(value))
                }
                Some(default) => {
                    if ty.join(self.ty(default)?) != ty {
                        ty = boundary(ty);
                    }
                    let local = default_key(&key, param.name());
                    Some(if nested {
                        let capture = Capture {
                            local: local.clone(),
                            id: local.clone(),
                            direct: false,
                            cell: false,
                        };
                        captures.push((capture, ty));
                        Fallback::Captured(local)
                    } else {
                        Fallback::Stored(local)
                    })
                }
                None => None,
            };
            params.push(ty);
            names.push(Some((param.name().to_string(), kind(args, index))));
            defaults.push(default);
        }
        for (param, kind, ty) in [
            (&args.vararg, Kind::Variadic, RustType::Tuple),
            (&args.kwarg, Kind::Keywords, RustType::Dict),
        ] {
            if let Some(param) = param {
                params.push(ty);
                names.push(Some((param.name.to_string(), kind)));
                defaults.push(None);
            }
        }
        let count = captures.len();
        let (captures, types): (Vec<Capture>, Vec<RustType>) = captures.into_iter().unzip();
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
        // A generator outlives the call that makes it.
        let yields = analysis::yields(def);
        let signature = Signature {
            module: self.module,
            name: key.clone(),
            last_effect,
            index: self.functions.len(),
            block,
            // A function reads its captures by value.
            borrowed: params
                .iter()
                .enumerate()
                .map(|(index, ty)| index >= captures.len() && !ty.is_copy() && !yields)
                .collect(),
            captures,
            params,
            names,
            defaults,
            returns: self.return_type(annotation)?,
            needs_wide: self.shared.kind == Crate::Library
                && self.module == 0
                && !nested
                && !block
                && exports::selected(self.program, def),
        };
        self.functions.insert(key, signature);
        Ok(())
    }

    // Poison unusable parameters so checking can continue after signature failure.
    pub(super) fn check_body(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        let parsed = &self.program.modules[self.module].parsed;
        for free in closure::free_names(&self.model, parsed, def) {
            self.poison(&free.name.id);
        }
        for param in &def.parameters {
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

    fn emit_function(
        &mut self,
        def: &StmtFunctionDef,
        sig: &Signature,
        id: &Ident,
        params: &[RustType],
        returns: RustType,
    ) -> Result<TokenStream> {
        // A capture the body does not read only passes through to sibling
        // calls, so it must not shadow the body's own names.
        let names = sig
            .captures
            .iter()
            .map(|capture| {
                if capture.direct {
                    capture.local.clone()
                } else {
                    inherited_key(&capture.id)
                }
            })
            .chain(parameters(def).map(|param| param.name.to_string()))
            .collect::<Vec<_>>();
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
            if sig.captures.get(index).is_some_and(|capture| capture.cell) {
                self.bind_cell(name, ty);
            } else {
                self.bind_parameter(name, ty);
            }
        }
        let yields = analysis::yields(def);
        self.returns = Some(if yields { RustType::None } else { returns });
        self.declared = rebinding::declared_globals(def);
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
                quote!(unreachable!("ty ruled out implicit return"))
            });
        }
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
        let args = names
            .iter()
            .zip(&borrowed)
            .map(|(name, &borrowed)| self.locals[name.as_str()].argument(borrowed))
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
                #body
            }
        })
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
            return Ok(quote!(unreachable!()));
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
        let declared = self.functions[&name].params[index];
        let wide = boundary(declared);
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
        for (param, fallback) in def.parameters.iter_non_variadic_params().zip(defaults) {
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
    pub(super) fn define(&mut self, def: &StmtFunctionDef, key: &str) {
        let name = def.name.as_str();
        if self.returns.is_some() {
            self.bound.insert(name.to_owned());
            return;
        }
        if self.functions.get(key).is_some_and(|sig| sig.block) {
            self.global(self.module, name, RustType::None);
        }
        self.bind_import(name);
    }

    // The parameter each argument binds, in the order Python evaluates the
    // arguments, and which parameters the call gives. The positional
    // arguments from the first starred one on have no known parameter.
    fn bind_arguments<'c>(
        &self,
        call: &'c ExprCall,
        sig: &Signature,
        name: &str,
    ) -> Result<(Bound<'c>, Vec<bool>)> {
        let invalid = || anyhow!("{}: invalid call to {name}", self.location(call.start()));
        let captured = sig.captures.len();
        let positions = sig.positions();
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
        let inherited = inherited_key(&capture.id);
        let key = if self.locals.contains_key(&inherited) {
            inherited
        } else {
            capture.local.clone()
        };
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

    // Read a value a nested function captures, preferring one this function
    // only passes through.
    fn captured_value(&self, id: &str, local: &str) -> Option<Typed> {
        self.captured(&inherited_key(id))
            .or_else(|| self.captured(local))
    }

    // Call a first-party function, filling in defaults for missing arguments.
    pub(super) fn invoke(
        &mut self,
        call: &ExprCall,
        mut sig: Signature,
        name: &str,
    ) -> Result<Typed> {
        let (bound, given) = self.bind_arguments(call, &sig, name)?;
        if unpacks(call) {
            return self.invoke_unpacking(call, sig, &bound, &given);
        }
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
        let staged = !ordered || emitted.iter().any(|(_, _, setup, _)| !setup.is_empty());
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
            match kind {
                Some(Kind::Variadic) => positional.push(value.0),
                Some(Kind::Keywords) => {
                    let (name, value) = (keyword_name(call, arg), value.0);
                    keywords.push(quote!((Value::Str(#name.to_owned()), #value)));
                }
                _ => arguments[index] = Some((arg.start(), value)),
            }
        }
        if let Some(index) = sig.variadic(Kind::Variadic) {
            let tuple = quote!(PyTuple::new(vec![#(#positional),*]));
            arguments[index] = Some((call.start(), (tuple, RustType::Tuple)));
        }
        if let Some(index) = sig.variadic(Kind::Keywords) {
            let dict = quote!(PyDict::from_pairs(vec![#(#keywords),*])?);
            arguments[index] = Some((call.start(), (dict, RustType::Dict)));
        }
        for (index, given) in given.iter().enumerate() {
            if !given && sig.defaults[index].is_some() {
                arguments[index] = Some((call.start(), self.fallback(&sig, index, call.start())?));
            }
        }
        let call = self.call_copy(sig, arguments, &reachable, &sources)?;
        Ok(if temporaries.iter().all(TokenStream::is_empty) {
            call
        } else {
            let (code, ty) = call;
            (quote!(({ #(#temporaries)* #code })), ty)
        })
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
            // Functions, classes, `range` objects and dict views have no
            // representation, and ty passes one only to a type variable.
            _ if matches!(self.ty(arg), Err(_) | Ok(RustType::Callable(_))) => {
                return Err(unrepresented(arg));
            }
            _ if sig.borrowed[index] => (TokenStream::new(), self.borrowed(arg)?),
            _ => (TokenStream::new(), self.expr(arg)?),
        })
    }

    // Evaluate an argument that the call collects or binds as a tagged value.
    fn collected(&mut self, arg: &Expr) -> Result<TokenStream> {
        if !analysis::unreachable(&self.model, arg.range())
            && matches!(
                self.ty(arg),
                Err(_) | Ok(RustType::Callable(_) | RustType::Generator | RustType::Iterable)
            )
        {
            return Err(Unsupported::error(
                arg,
                "unsupported-operation",
                "passing a function, a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument",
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
    // a parameter merge as they run, as `CPython` merges them. They bind
    // when the call runs.
    fn invoke_unpacking(
        &mut self,
        call: &ExprCall,
        mut sig: Signature,
        bound: &Bound,
        given: &[bool],
    ) -> Result<Typed> {
        let mut statements = Vec::new();
        let mut arguments = self.capture_arguments(&mut sig, call.start())?;
        let mut reachable = vec![true; sig.params.len()];
        let mut sources = vec![None; sig.params.len()];
        let function = format!("{}.{}()", self.program.modules[sig.module].name, sig.name);
        statements.push(quote!(let mut rest = rt::arguments::Arguments::new(#function);));
        let mut items = Items::default();
        for step in steps(call, &sig, bound) {
            let (index, arg) = match step {
                Step::Pass(index, arg) => (index, arg),
                Step::Push(arg) => {
                    let value = self.collected(arg)?;
                    items.positional(self.ty(arg)?);
                    statements.push(quote!(rest.push(#value);));
                    continue;
                }
                Step::Extend(starred) => {
                    if let Some(item) = self.starred_item(&starred.value)? {
                        items.positional(item);
                    }
                    let iterable = self.starred(starred)?;
                    statements.push(quote!(rest.extend(#iterable)?;));
                    continue;
                }
                Step::Hold(arg) => {
                    let value = self.collected(arg)?;
                    items.keyword(self.ty(arg)?);
                    let temporary = format_ident!("v{}", arg.start().to_u32());
                    statements.push(quote!(let #temporary = #value;));
                    continue;
                }
                Step::Named(named) => {
                    for (name, held) in named {
                        statements.push(if let Some(arg) = held {
                            let temporary = format_ident!("v{}", arg.start().to_u32());
                            quote!(rest.keyword(#name, #temporary)?;)
                        } else {
                            quote!(rest.named(&[#name])?;)
                        });
                    }
                    continue;
                }
                Step::Unpack(mapping) => {
                    let code = self.string_mapping(mapping)?;
                    items.keyword(self.mutable_item_type(mapping, RustType::Dict)?);
                    statements.push(quote!(rest.unpack(&#code)?;));
                    continue;
                }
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
            arguments[index] = Some((arg.start(), value));
        }
        let captured = sig.captures.len();
        statements.push(bind_unpacked(call, &sig, bound, &given[captured..]));
        for index in captured..sig.params.len() {
            if arguments[index].is_some() {
                continue;
            }
            let slot = Literal::usize_unsuffixed(index - captured);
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
        let (code, ty) = self.call_copy(sig, arguments, &reachable, &sources)?;
        Ok((quote!(({ #(#statements)* #code })), ty))
    }

    // Borrow the dict that `**` unpacks. CPython checks its keys only once the
    // call runs.
    fn string_mapping(&mut self, mapping: &Expr) -> Result<TokenStream> {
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
    // tuple, whose items ty checks one by one.
    fn starred_item(&self, iterable: &Expr) -> Result<Option<RustType>> {
        let class = match self.ty(iterable)? {
            RustType::Tuple => return Ok(None),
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
            let value = if capture.cell {
                self.capture_cell(capture, sig.params[index], at)?
            } else {
                self.captured_value(&capture.id, &capture.local)
            }
            .ok_or_else(|| anyhow!("{}: unbound capture {}", self.location(at), capture.id))?;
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
        let id = sig.path(self.module, wide);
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
            None => bail!("{}: missing argument", self.location(at)),
        })
    }

    // Keep local calls and calls from other modules on the same signature.
    fn update_signature(&mut self, module: usize, name: &str, update: impl Fn(&mut Signature)) {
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

// Report whether a call unpacks an iterable or a mapping.
fn unpacks(call: &ExprCall) -> bool {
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

/// Bind the arguments that the source does not match to a parameter. `given`
/// tells which parameters the source passes.
fn bind_unpacked(call: &ExprCall, sig: &Signature, bound: &Bound, given: &[bool]) -> TokenStream {
    let captured = sig.captures.len();
    let parameters = sig.names[captured..]
        .iter()
        .zip(&sig.defaults[captured..])
        .map(|(name, default)| {
            let (name, kind) = name.as_ref().expect("only captures are unnamed");
            let (kind, collects) = match kind {
                Kind::PositionalOnly => (quote!(PositionalOnly), false),
                Kind::Positional => (quote!(Positional), false),
                Kind::KeywordOnly => (quote!(KeywordOnly), false),
                Kind::Variadic => (quote!(Variadic), true),
                Kind::Keywords => (quote!(Keywords), true),
            };
            let required = default.is_none() && !collects;
            quote!(rt::arguments::Parameter::new(#name, rt::arguments::Kind::#kind, #required))
        });
    let passed = sig.names[captured..]
        .iter()
        .zip(given)
        .map(|(name, &given)| given && !matches!(name, Some((_, Kind::Variadic | Kind::Keywords))));
    let leading = bound
        .iter()
        .take(leading(call))
        .filter(|&&(index, _)| index < sig.positions())
        .count();
    let leading = Literal::usize_unsuffixed(leading);
    let qualname = &sig.name;
    quote! {
        let mut bound =
            rest.bind(#qualname, &[#(#parameters),*], &[#(#passed),*], #leading)?;
    }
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
    // Evaluate a keyword argument for `**kwargs`.
    Hold(&'c Expr),
    // Merge the names of a run of keyword arguments, with the values that
    // `**kwargs` receives.
    Named(Vec<(&'c str, Option<&'c Expr>)>),
    // Merge the entries of a mapping.
    Unpack(&'c Expr),
}

// The steps of a call that unpacks arguments, in the order `CPython` takes
// them: the positional arguments, then the keywords, merging each run of
// named keywords when a mapping or the end follows it.
fn steps<'c>(call: &'c ExprCall, sig: &Signature, bound: &Bound<'c>) -> Vec<Step<'c>> {
    let leading = leading(call);
    let mut steps: Vec<Step> = bound[..leading]
        .iter()
        .map(|&(index, arg)| match sig.names[index] {
            Some((_, Kind::Variadic)) => Step::Push(arg),
            _ => Step::Pass(index, arg),
        })
        .chain(call.arguments.args[leading..].iter().map(|arg| match arg {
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
        "type variable that stands for a function, a class, a generator, a `range` or a dict view",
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
