use anyhow::{Result, anyhow, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, StmtRaise};
use ruff_text_size::Ranged;

use super::Emitter;
use crate::analysis::exceptions::{self, Raised};

impl Emitter<'_, '_> {
    // Python makes the exception before its cause. Nothing can read the cause,
    // but making it can raise another exception.
    pub(super) fn raise(&mut self, raise: &StmtRaise) -> Result<()> {
        let Some(exception) = &raise.exc else {
            bail!("{}: no exception to raise", self.location(raise.start()));
        };
        let exception = self.exception(exception)?;
        let code = if let Some(cause) = exceptions::cause(raise) {
            let cause = self.exception(cause)?;
            quote!({
                let exception = #exception;
                let _ = #cause;
                return Err(exception);
            })
        } else {
            quote!(return Err(#exception);)
        };
        self.push(code);
        Ok(())
    }

    fn exception(&mut self, expr: &Expr) -> Result<TokenStream> {
        let raised = Raised::of(&self.model, expr)
            .map_err(|error| anyhow!("{}: {}", self.location(expr.start()), error.message()))?;
        let class = format_ident!("{}", raised.class);
        let argument = if let Some(argument) = raised.argument {
            let value = self.boxed(argument)?;
            quote!(Some(#value))
        } else {
            quote!(None)
        };
        Ok(quote!(rt::Exception::raised(rt::ExceptionKind::#class, #argument)))
    }
}
