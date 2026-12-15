//! Collect signatures before emitting bodies so recursive calls can resolve.

use anyhow::{Result, anyhow, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Stmt, StmtFunctionDef};
use ruff_text_size::Ranged;
use ty_python_semantic::{HasType, types::Type};

use super::{Crate, Emitter, Signature, expr, stmt};
use crate::rust_type::RustType;
use crate::syntax;

// An int parameter can receive a bool. An annotation never coerces the argument.
fn boundary(ty: RustType) -> RustType {
    match ty {
        RustType::Int | RustType::F64 | RustType::Complex => RustType::Number,
        RustType::Optional(inner) => boundary(*inner).optional(),
        other => other,
    }
}

impl Emitter<'_, '_> {
    // Declare a module's functions. In a rejected program, a function that
    // cannot declare is skipped, its unit falls back, and statements that
    // call it are skipped.
    pub(super) fn declare_all(&mut self, suite: &[&Stmt]) -> Result<()> {
        let rejected = self.shared.gated.iter().any(|ranges| !ranges.is_empty());
        for stmt in suite {
            if let Stmt::FunctionDef(def) = stmt
                && let Err(error) = self.declare(def)
            {
                if !rejected {
                    return Err(error);
                }
                self.shared.undeclared.insert((self.module, def.start()));
                self.shared.silenced.push((self.module, def.name.range()));
            }
        }
        Ok(())
    }

    fn declare(&mut self, def: &StmtFunctionDef) -> Result<()> {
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
            let ty = boundary(self.ty(annotation)?);
            let default = match param.default.as_deref() {
                Some(default) if syntax::constant(default) => Some(self.expected(default, ty)?),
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
            id: {
                let id = format_ident!("f{}", self.functions.len());
                quote!(#id)
            },
            params,
            defaults,
            returns: boundary(self.ty(annotation)?),
        };
        self.functions.insert(def.name.to_string(), signature);
        Ok(())
    }

    // Check the body of a function that did not declare, for the emitter's
    // own rejections. Parameters without a usable type read as the names of
    // rejected statements do.
    pub(super) fn check_body(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        let mut parameters = 0;
        for param in def.parameters.iter_non_variadic_params() {
            let name = param.name().as_str();
            match param.parameter.annotation.as_deref().map(|a| self.ty(a)) {
                Some(Ok(ty)) => {
                    self.bind_parameter(name, boundary(ty));
                    parameters += 1;
                }
                _ => self.poison(name),
            }
        }
        for param in [&def.parameters.vararg, &def.parameters.kwarg]
            .into_iter()
            .flatten()
        {
            self.poison(param.name.as_str());
        }
        let returns = def.returns.as_deref().and_then(|a| self.ty(a).ok());
        self.returns = Some(returns.map_or(RustType::Value, boundary));
        let body = self.block(&def.body);
        self.returns = None;
        self.finish_scope(parameters);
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
        for (param, &ty) in def.parameters.iter_non_variadic_params().zip(&sig.params) {
            self.bind_parameter(param.name().as_str(), ty);
        }
        self.returns = Some(sig.returns);
        let mut body = self.block(&def.body)?;
        if !stmt::always_returns(&def.body) {
            // Falling off the end returns `None`, when the annotation allows it.
            body.extend(
                if let Some(none) = expr::convert((quote!(()), RustType::None), sig.returns)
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
        let locals = self.finish_scope(sig.params.len());
        self.returns = None;
        let (id, returns) = (&sig.id, sig.returns);
        Ok(quote! {
            #visibility fn #id(#(#args),*) -> rt::Result<#returns> {
                #locals
                #body
            }
        })
    }
}
