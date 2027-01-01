//! Run the decorators of functions.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_text_size::TextRange;

use super::{Emitter, Unsupported, expr, operands::Operand, stmt, stored};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // Run a def that has decorators, as Python does: evaluate the decorator
    // expressions top to bottom, then the defaults, then make the function,
    // then call the decorators bottom to top. The last call returns the value
    // that the def's name holds.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn decorated_definition(
        &mut self,
        name: &str,
        name_range: TextRange,
        key: &str,
        ty: RustType,
        decorators: &[(TextRange, Operand<'_>)],
        store_defaults: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        // Only a rejected nested def is undeclared, and its rejection is reported.
        let Some(sig) = self.functions.get(key).cloned() else {
            return Ok(());
        };
        stored::check_storable(&sig, &name_range)?;
        let value = self.decorate(decorators, store_defaults, |scope| {
            scope.stored_function(sig, &name_range)
        })?;
        let value = expr::checked(value, ty)?;
        self.bind(name, name_range, value.0, value.1)
    }

    // What `decorators` make of the function that `make` returns.
    pub(super) fn decorate(
        &mut self,
        decorators: &[(TextRange, Operand<'_>)],
        store_defaults: impl FnOnce(&mut Self) -> Result<()>,
        make: impl FnOnce(&mut Self) -> Result<TokenStream>,
    ) -> Result<TokenStream> {
        let mut callees = Vec::new();
        for (range, expression) in decorators {
            let (code, ty) = self.value_operand(expression)?;
            if ty != RustType::Function {
                return Err(Unsupported::operation(
                    &expression.range(),
                    "a decorator that is not a function",
                ));
            }
            let callee = format_ident!("d{}", range.start().to_u32());
            let code = stmt::ungroup(code);
            self.push(quote!(let #callee = #code;));
            callees.push(callee);
        }
        store_defaults(self)?;
        let function = make(self)?;
        let mut value = expr::boxed((function, RustType::Function));
        for callee in callees.iter().rev() {
            value = quote!(#callee.call(&mut [#value])?);
        }
        Ok(value)
    }
}
