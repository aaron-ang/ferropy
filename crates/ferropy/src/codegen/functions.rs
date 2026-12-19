//! Collect signatures before emitting bodies so recursive calls can resolve.

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    AnyParameterRef, Expr, ExprCall, Operator, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::{HasType, types::Type};

use super::{
    Crate, Emitter, Signature,
    expr::{self, Typed},
    library,
};
use crate::analysis::{self, flow};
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
fn call_free(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::FunctionDef(def) => {
            def.decorator_list.is_empty()
                && def
                    .parameters
                    .iter_non_variadic_params()
                    .filter_map(|param| param.default.as_deref())
                    .all(syntax::constant)
                && def
                    .parameters
                    .iter()
                    .filter_map(AnyParameterRef::annotation)
                    .chain(def.returns.as_deref())
                    .all(plain_annotation)
        }
        Stmt::Pass(_) | Stmt::Import(_) | Stmt::ImportFrom(_) => true,
        Stmt::Expr(s) => literal_display(&s.value),
        Stmt::Assign(s) => s.targets.iter().all(Expr::is_name_expr) && literal_display(&s.value),
        Stmt::AnnAssign(s) => {
            s.target.is_name_expr()
                && plain_annotation(&s.annotation)
                && s.value.as_deref().is_none_or(literal_display)
        }
        _ => false,
    }
}

// Report whether an expression holds only literals and displays of them,
// which build builtin objects without calling any function. Hashing a
// literal set element or dict key runs no user code either.
fn literal_display(expr: &Expr) -> bool {
    CallFree::check(expr, false)
}

// Report whether an annotation names types with only names, attributes,
// subscripts, `|` unions and literals. Their hooks, such as
// `__class_getitem__` or a metaclass operator, cannot call this module's
// functions: the gate rejects class definitions, so only imported classes
// define them, and an imported module cannot reach this one.
fn plain_annotation(expr: &Expr) -> bool {
    CallFree::check(expr, true)
}

struct CallFree {
    annotation: bool,
    free: bool,
}

impl CallFree {
    fn check(expr: &Expr, annotation: bool) -> bool {
        let mut visitor = Self {
            annotation,
            free: true,
        };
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
            Expr::Name(_) | Expr::Attribute(_) | Expr::Subscript(_) if self.annotation => {
                visitor::walk_expr(self, expr);
            }
            Expr::BinOp(op) if self.annotation && op.op == Operator::BitOr => {
                visitor::walk_expr(self, expr);
            }
            _ if syntax::constant(expr) => {}
            Expr::BytesLiteral(_) | Expr::EllipsisLiteral(_) => {}
            _ => self.free = false,
        }
    }
}

impl Emitter<'_, '_> {
    // Declare a module's functions. In a rejected program, a function that
    // cannot declare is skipped and its unit falls back, as do statements
    // that call it.
    pub(super) fn declare_all(&mut self, suite: &[&Stmt]) -> Result<()> {
        let mut last_effect = TextSize::default();
        for stmt in suite {
            if !call_free(stmt) {
                last_effect = stmt.end();
            }
            if let Stmt::FunctionDef(def) = stmt
                && let Err(error) = self.declare(def, last_effect)
            {
                if !self.shared.rejected() {
                    return Err(error);
                }
                self.shared.undeclared.push((self.module, def.name.range()));
            }
        }
        Ok(())
    }

    fn declare(&mut self, def: &StmtFunctionDef, last_effect: TextSize) -> Result<()> {
        let args = &def.parameters;
        if def.is_async
            || !def.decorator_list.is_empty()
            || def.type_params.is_some()
            || args.vararg.is_some()
            || args.kwarg.is_some()
            || !args.kwonlyargs.is_empty()
        {
            bail!(
                "{}: unsupported function signature",
                self.location(def.start())
            );
        }
        let mut params = Vec::new();
        let mut defaults = Vec::new();
        for param in args.iter_non_variadic_params() {
            let annotation = param.parameter.annotation.as_deref().ok_or_else(|| {
                anyhow!("{}: unannotated parameter", self.location(param.start()))
            })?;
            // Start with the annotation's representation. Only an `int`
            // (possibly optional) can widen when a caller supplies a `bool`.
            let mut ty = self.ty(annotation)?;
            let default = match param.default.as_deref() {
                Some(default) if syntax::constant(default) => {
                    let value = self.expr(default)?;
                    if ty.join(value.1) != ty {
                        ty = boundary(ty);
                    }
                    self.converted(value.clone(), ty, default.start())?;
                    Some(value)
                }
                Some(default) => bail!(
                    "{}: only literal constant defaults are supported",
                    self.location(default.start())
                ),
                None => None,
            };
            params.push(ty);
            defaults.push(default);
        }
        let annotation = def
            .returns
            .as_deref()
            .ok_or_else(|| anyhow!("{}: unannotated return", self.location(def.start())))?;
        // The first definition keeps its signature, which its body emits with.
        if self.functions.contains_key(def.name.as_str()) {
            bail!("{}: duplicate function", self.location(def.start()));
        }
        let signature = Signature {
            module: self.module,
            name: def.name.to_string(),
            last_effect,
            index: self.functions.len(),
            params,
            defaults,
            returns: self.ty(annotation)?,
            needs_wide: self.shared.kind == Crate::Library
                && self.module == 0
                && library::exported(def.name.as_str()),
        };
        self.functions.insert(def.name.to_string(), signature);
        Ok(())
    }

    // Check the body of a function that did not declare, for the emitter's
    // own rejections. Parameters without a usable type are poisoned, like
    // the names rejected statements assign.
    pub(super) fn check_body(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        for param in &def.parameters {
            let annotation = param.annotation().filter(|_| !param.is_variadic());
            match annotation.map(|annotation| self.ty(annotation)) {
                Some(Ok(ty)) => self.bind_parameter(param.name(), boundary(ty)),
                _ => self.poison(param.name()),
            }
        }
        let returns = def.returns.as_deref().and_then(|a| self.ty(a).ok());
        self.returns = Some(returns.map_or(RustType::Value, boundary));
        let body = self.block(&def.body);
        self.returns = None;
        self.finish_scope(0);
        body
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

    pub(super) fn function(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        let sig = self.functions[def.name.as_str()].clone();
        self.function = Some(sig.name.clone());
        let item = self.emit_function(def, &sig.id(), &sig.params, sig.returns);
        self.function = None;
        item
    }

    // The copy of a library function that takes each parameter at its
    // boundary type, for the wrapper to call with an argument that is not
    // exact. It emits nothing when no parameter is narrower.
    pub(super) fn wide_function(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        let sig = self.functions[def.name.as_str()].clone();
        let params = sig.params.iter().copied().map(boundary).collect::<Vec<_>>();
        if params == sig.params {
            return Ok(TokenStream::new());
        }
        self.wide_body = true;
        let item = self.emit_function(def, &wide_id(&sig), &params, boundary(sig.returns));
        self.wide_body = false;
        item
    }

    fn emit_function(
        &mut self,
        def: &StmtFunctionDef,
        id: &Ident,
        params: &[RustType],
        returns: RustType,
    ) -> Result<TokenStream> {
        for (param, &ty) in def.parameters.iter_non_variadic_params().zip(params) {
            self.bind_parameter(param.name().as_str(), ty);
        }
        self.returns = Some(returns);
        let mut body = self.block(&def.body)?;
        if !flow::always_returns(&def.body) {
            // Falling off the end returns `None`, when the annotation allows it.
            body.extend(
                if let Some(none) = expr::convert((quote!(()), RustType::None), returns)
                    .filter(|_| self.returns_none(def))
                {
                    quote!(Ok(#none))
                } else {
                    // ty can prove more paths unreachable than rustc can.
                    quote!(unreachable!("ty ruled out implicit return"))
                },
            );
        }
        let args = def
            .parameters
            .iter_non_variadic_params()
            .map(|p| self.locals[p.name().as_str()].declaration())
            .collect::<Vec<_>>();
        // Other modules call a module's functions, and a library's root calls
        // its entry module's.
        let visibility =
            (self.module != 0 || self.shared.kind == Crate::Library).then(|| quote!(pub(crate)));
        let locals = self.finish_scope(params.len());
        self.returns = None;
        Ok(quote! {
            #visibility fn #id(#(#args),*) -> rt::Result<#returns> {
                #locals
                #body
            }
        })
    }

    // A return can widen the signature after callers have already used it.
    // Keep the runtime kind of a bool even when ty accepts it as an int.
    pub(super) fn return_value(&mut self, expr: &Expr, target: RustType) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(quote!(unreachable!()));
        }
        let value = self.expr(expr)?;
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

    // Call a first-party function, filling in defaults for missing arguments.
    pub(super) fn invoke(
        &mut self,
        call: &ExprCall,
        mut sig: Signature,
        name: &str,
    ) -> Result<Typed> {
        let args = call.arguments.args.as_ref();
        let given = args.len();
        if given > sig.params.len() || sig.defaults[given..].iter().any(Option::is_none) {
            bail!("{}: invalid call to {name}", self.location(call.start()));
        }
        // Choose a copy before converting any argument. A later argument
        // can require the wide copy, which takes every parameter wide.
        let mut arguments = Vec::with_capacity(given);
        let mut wide = false;
        for (index, arg) in args.iter().enumerate() {
            let ty = sig.params[index];
            if analysis::unreachable(&self.model, arg.range()) {
                arguments.push((quote!(unreachable!()), ty));
                continue;
            }
            let value = self.expr(arg)?;
            let target = boundary(ty);
            if target != ty && ty.join(value.1) != ty {
                if self.wide_body {
                    wide = true;
                } else {
                    self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = target);
                    sig.params[index] = target;
                }
            }
            arguments.push(value);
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
        for ((arg, value), &ty) in args.iter().zip(arguments).zip(&sig.params) {
            values.push(self.converted(value, ty, arg.start())?);
        }
        for (default, &ty) in sig.defaults[given..].iter().zip(&sig.params[given..]) {
            let default = default
                .clone()
                .expect("every missing argument has a default");
            values.push(
                expr::convert(default, ty).expect("a default converts to its parameter's type"),
            );
        }
        let id = sig.path(self.module, wide);
        Ok((quote!(#id(#(#values),*)?), sig.returns))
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

// The name of a function's copy with wide parameters.
pub(super) fn wide_id(sig: &Signature) -> Ident {
    format_ident!("f{}_wide", sig.index)
}
