//! Default values of parameters.

use anyhow::{Result, anyhow};

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};

use super::{
    Emitter, Mismatch, Signature,
    expr::{self, Typed},
    library,
    state::{Capture, Fallback},
    stmt,
};

use super::functions::{Implicit, boundary};
use crate::exports;
use crate::program::Program;
use crate::rust_type::RustType;
use crate::syntax;

impl Emitter<'_, '_> {
    // Find how a call takes a parameter's default, whose type can widen the
    // parameter's type `ty`. The def stores a default that is not constant in
    // `local`, which a nested function adds to its captures.
    pub(super) fn declare_default(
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

    // Store the defaults that a def evaluates, in order, for calls to read:
    // a top-level function's in module state, a nested function's in locals.
    // Then check the names in its annotations.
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
                    let (path, _) = self.global(self.module, key, value.1);
                    let storage = self.widen_global(self.module, key, value.1);
                    let value = stmt::ungroup(self.converted(value, storage, default.start())?);
                    self.push(quote!(rt::Global::store(&#path, #value);));
                    continue;
                }
                Some(Fallback::Captured(key)) => (key, self.expr(default)?),
                _ => continue,
            };
            self.bind(value, default.range(), ty.0, ty.1)?;
        }
        self.check_signature(def)
    }

    // The functions that C ABI wrappers call for an argument they are not
    // given. Each runs the module's code first, as the root wrapper does, and
    // returns the value in the type the root wrapper takes.
    pub(super) fn c_abi_defaults(&mut self, program: &Program) -> Result<TokenStream> {
        let mut items = TokenStream::new();
        for (position, def) in exports::functions(program).enumerate() {
            let Some(sig) = self.functions.get(def.name.as_str()).cloned() else {
                continue;
            };
            for (index, param) in def.parameters.iter_non_variadic_params().enumerate() {
                let Some(default) = param.default.as_deref() else {
                    continue;
                };
                let optional = matches!(sig.annotated[index].0, RustType::Optional(_));
                if !takes_given(Some(default), optional) {
                    continue;
                }
                let at = default.range().start();
                let wide = boundary(sig.params[index]);
                let fallback = self.fallback(&sig, index, at)?;
                let value = self.converted(fallback, wide, at)?;
                let id = format_ident!("default_{position}_{index}");
                let ty = library::qualified(&wide);
                items.extend(quote! {
                    pub(crate) fn #id() -> Result<#ty, rt::Error> {
                        enter()?;
                        Ok(#value)
                    }
                });
            }
        }
        Ok(items)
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
            Some(Fallback::Called(key)) => {
                let (path, _) = self.global(sig.module, key, RustType::Function);
                let called = quote!(rt::Global::get(&#path).call(&mut [])?);
                expr::checked(called, boundary(sig.params[index]))?
            }
            None => {
                return Err(Mismatch::error(format!(
                    "{}: missing argument",
                    self.location(at)
                )));
            }
        })
    }
}

// Whether a C ABI call takes a flag that says whether it gives the argument.
// An optional parameter that defaults to `None` needs none: its `has_` flag
// alone already means None.
pub(super) fn takes_given(default: Option<&Expr>, optional: bool) -> bool {
    default.is_some_and(|default| !(optional && matches!(default, Expr::NoneLiteral(_))))
}

// The module state or local that holds the default a def evaluated for a
// parameter, under a name that no Python name can spell.
pub(super) fn default_key(key: &str, param: &str) -> String {
    format!("the default of `{param}` in `{key}`")
}
