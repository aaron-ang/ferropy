//! The builtins that yield items as the consumer asks for them: `enumerate`
//! and `zip`. Their result is a generator that holds the passes over their
//! iterables.

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, Keyword};
use ruff_text_size::Ranged;

use super::expr::Typed;
use super::operands::Operand;
use super::{Emitter, Unsupported};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // Emit a call of `enumerate` or `zip`. Python evaluates the arguments, and
    // then `zip` reads `strict`, and each builtin calls `iter` on its
    // iterables in order. `enumerate` converts its start after the `iter`
    // call, since an `__index__` can run code.
    pub(super) fn lazy_builtin(&mut self, call: &ExprCall, name: &str) -> Result<Typed> {
        let args = call.arguments.args.as_ref();
        let keywords = call.arguments.keywords.as_ref();
        let unsupported = || {
            Unsupported::error(
                &call.range(),
                "unsupported-operation",
                format!("`{name}` with these arguments"),
                false,
            )
        };
        if name == "enumerate" {
            let (iterable, start) = match (args, keywords) {
                ([iterable], []) => (iterable, None),
                ([iterable], [Keyword { arg, value, .. }])
                    if arg.as_ref().is_some_and(|arg| arg.as_str() == "start") =>
                {
                    (iterable, Some(value))
                }
                ([iterable, start], []) => (iterable, Some(start)),
                _ => return Err(unsupported()),
            };
            return self.enumerate(iterable, start);
        }
        let mut strict = None;
        for keyword in keywords {
            match &keyword.arg {
                Some(arg) if arg.as_str() == "strict" && strict.is_none() => {
                    strict = Some(&keyword.value);
                }
                _ => return Err(unsupported()),
            }
        }
        self.zip(args, strict)
    }

    // Emit `enumerate(iterable)` or `enumerate(iterable, start)`.
    fn enumerate(&mut self, iterable: &Expr, start: Option<&Expr>) -> Result<Typed> {
        let name = format_ident!("part0");
        let (value, source) = self.iterable_source(iterable, &name, true)?;
        let (start_bind, start_code) = match start {
            Some(start) => {
                let (code, ty) = self.expr(start)?;
                let at = start.start();
                let operand = Operand::Value((quote!(start_value), ty), at);
                let index = self.integer_operand(&operand)?;
                (quote!(let start_value = #code;), index)
            }
            None => (TokenStream::new(), quote!(PyInt::from(0))),
        };
        Ok((
            quote!({
                let #name = #value;
                #start_bind
                let pass = #source.pass()?;
                let start = #start_code;
                rt::lazy::enumerate(pass, start)
            }),
            RustType::Generator,
        ))
    }

    // Emit `zip(iterables..., strict=strict)`. Every argument is evaluated
    // first, a starred one into its items, and then `iter` runs on each
    // item in order.
    fn zip(&mut self, args: &[Expr], strict: Option<&Expr>) -> Result<Typed> {
        let mut binds = Vec::new();
        let mut sources = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let name = format_ident!("part{index}");
            if let Expr::Starred(starred) = arg {
                let items = self.starred(starred)?;
                binds.push(quote!(let #name = #items.starred()?;));
                sources.push(value_passes(&name));
            } else {
                let (value, source) = self.iterable_source(arg, &name, true)?;
                binds.push(quote!(let #name = #value;));
                sources.push(quote!(passes.push(#source.pass()?);));
            }
        }
        let (strict_bind, strict_read) = match strict {
            Some(strict) => {
                let (code, ty) = self.expr(strict)?;
                let truth = self.truth_of(strict.range(), &quote!(strict_value), ty)?;
                (quote!(let strict_value = #code;), truth)
            }
            None => (TokenStream::new(), quote!(false)),
        };
        Ok((
            quote!({
                #(#binds)*
                #strict_bind
                let strict = #strict_read;
                let mut passes: Vec<rt::Generator> = Vec::new();
                #(#sources)*
                rt::lazy::zip(passes, strict)
            }),
            RustType::Generator,
        ))
    }
}

// Push the pass over each item of a starred argument, which is a value.
fn value_passes(items: &Ident) -> TokenStream {
    quote!(for item in #items {
        passes.push(rt::Source::from_value(item)?.pass()?);
    })
}
