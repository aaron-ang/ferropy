//! Collect signatures before emitting bodies so recursive calls can resolve.

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::{HasType, types::Type};

use super::{Crate, Emitter, Signature, expr, finals, stmt};
use crate::rust_type::RustType;
use crate::{analysis, syntax};

// The type that holds any argument an annotation admits, such as a `bool`
// for `int`. An annotation never coerces the argument.
pub(super) fn boundary(ty: RustType) -> RustType {
    match ty {
        RustType::Int | RustType::F64 | RustType::Complex => RustType::Number,
        RustType::Optional(inner) => boundary(*inner).optional(),
        other => other,
    }
}

// An `int` parameter starts as `PyInt`, and widens to its boundary type once
// a caller or its own body may give it anything but an exact `int`.
fn narrow(ty: RustType) -> RustType {
    if ty == RustType::Int {
        ty
    } else {
        boundary(ty)
    }
}

impl Emitter<'_, '_> {
    // Declare a module's functions. In a rejected program, a function that
    // cannot declare is skipped and its unit falls back, as do statements
    // that call it.
    pub(super) fn declare_all(&mut self, suite: &[&Stmt]) -> Result<()> {
        let mut last_effect = TextSize::default();
        for stmt in suite {
            if !finals::inert(stmt) {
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
            let mut ty = narrow(self.ty(annotation)?);
            let default = match param.default.as_deref() {
                Some(default) if syntax::constant(default) => {
                    let value = self.expr(default)?;
                    if value.1 != ty {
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
            returns: boundary(self.ty(annotation)?),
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
        self.emit_function(def, &wide_id(&sig), &params, sig.returns)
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
        if !stmt::always_returns(&def.body) {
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

    // Widen parameter `index` of the function being emitted to hold `ty`, and
    // return its new storage. Return `None` if its boundary type cannot.
    pub(super) fn widen_parameter(&mut self, index: usize, ty: RustType) -> Option<RustType> {
        let name = self.function.clone()?;
        let declared = self.functions[&name].params[index];
        let wide = boundary(declared);
        if wide == declared || wide.join(ty) != wide {
            return None;
        }
        self.set_parameter(self.module, &name, index, wide);
        self.retry = true;
        Some(wide)
    }

    // Convert argument `index` of a call to `sig`, which ty proves fits its
    // annotation. A narrowed parameter widens unless the argument is exact.
    pub(super) fn argument(
        &mut self,
        sig: &Signature,
        index: usize,
        arg: &Expr,
    ) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, arg.range()) {
            return Ok(quote!(unreachable!()));
        }
        let value = self.expr(arg)?;
        let mut ty = sig.params[index];
        let wide = boundary(ty);
        if value.1 != ty && wide != ty {
            self.set_parameter(sig.module, &sig.name, index, wide);
            ty = wide;
        }
        self.converted(value, ty, arg.start())
    }

    fn set_parameter(&mut self, module: usize, name: &str, index: usize, ty: RustType) {
        if module == self.module {
            self.functions
                .get_mut(name)
                .expect("the function is declared")
                .params[index] = ty;
        }
        self.shared.signatures[module]
            .get_mut(name)
            .expect("the function is declared")
            .params[index] = ty;
        self.shared.retry = true;
    }
}

// The name of a function's copy with wide parameters.
pub(super) fn wide_id(sig: &Signature) -> Ident {
    format_ident!("f{}_wide", sig.index)
}
