//! Run the decorators of functions.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::StmtFunctionDef;
use ruff_text_size::Ranged;

use super::{Emitter, Unsupported, expr, stmt, stored};
use crate::analysis::decorators;
use crate::marker;

use crate::rust_type::RustType;

impl Emitter<'_, '_> {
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
        // The marker returns its function unchanged, so it has no code.
        let running = if marker::marked(self.program, self.module, def) {
            Vec::new()
        } else {
            decorators::running(&self.model, def)
        };
        for decorator in running {
            let (code, ty) = self.expr(&decorator.expression)?;
            if ty != RustType::Function {
                return Err(Unsupported::operation(
                    &decorator.expression,
                    "a decorator that is not a function",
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
}
