//! Emit what a generator's body and the code that drives it hand to each other.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprAttribute, ExprYield, ExprYieldFrom};
use ruff_text_size::Ranged;

use super::{
    Emitter, coroutines, exceptions,
    expr::{self, Typed},
    stmt::ungroup,
};
use crate::hir::ops::HirPythonVersion;
use crate::{
    analysis::{aliases::InferredType, exceptions::Attribute},
    hir::resolve::types as resolve_types,
    rust_type::RustType,
};

impl Emitter<'_, '_> {
    pub(super) fn yield_item(&mut self, expr: &ExprYield) -> Result<()> {
        let item = self.yielded(expr)?;
        self.yield_value(&item, self.produces);
        Ok(())
    }

    // The tagged item that a `yield` hands to the consumer.
    fn yielded(&mut self, expr: &ExprYield) -> Result<TokenStream> {
        match &expr.value {
            Some(value) => Ok(ungroup(self.boxed(value)?)),
            None => Ok(quote!(Value::None)),
        }
    }

    // Suspend the generator's body, once the temporary values of `item` are
    // dropped. `produces` tells whether the generator is asynchronous.
    pub(super) fn yield_value(&mut self, item: &TokenStream, produces: bool) {
        let item = ungroup(item.clone());
        let hand = if produces {
            quote!(produced)
        } else {
            quote!(item)
        };
        self.push(quote!(let item = #item; yields.#hand(item).await?;));
    }

    pub(super) fn yield_from(&mut self, expr: &ExprYieldFrom) -> Result<()> {
        let delegate = self.delegate(expr)?;
        self.push(quote!(let items = #delegate; yields.all(items).await?;));
        Ok(())
    }

    // The iterable whose items a `yield from` hands to the consumer.
    fn delegate(&mut self, expr: &ExprYieldFrom) -> Result<TokenStream> {
        let iterable = self.iterable(&expr.value)?;
        self.converted(iterable, RustType::Iterable, expr.value.start())
    }

    // The value of a `yield`, which is what the consumer sends. A generator
    // whose annotation leaves out `None` still receives it from `next`, which
    // the conversion rejects.
    pub(super) fn sent(&mut self, expr: &ExprYield, inferred: RustType) -> Result<Typed> {
        let item = self.yielded(expr)?;
        let hand = if self.produces {
            quote!(produced)
        } else {
            quote!(sent)
        };
        let value = quote!(({ let item = #item; yields.#hand(item).await? }));
        self.resumed(value, expr, inferred)
    }

    // The value of a `yield from`, which is what the subgenerator returns.
    pub(super) fn delegated(&mut self, expr: &ExprYieldFrom, inferred: RustType) -> Result<Typed> {
        let delegate = self.delegate(expr)?;
        let value = quote!(({ let items = #delegate; yields.all(items).await? }));
        self.resumed(value, expr, inferred)
    }

    // Unbox the value with which the body goes on. Only `None` can be there
    // against its declared type, so a type with `None` needs no check.
    pub(super) fn resumed(
        &self,
        value: TokenStream,
        node: &impl InferredType,
        inferred: RustType,
    ) -> Result<Typed> {
        let admitted = resolve_types::admitted_excluding_none(&self.resolve(), node)
            .map(expr::render_admitted);
        expr::conforming(value, inferred, admitted.as_ref())
    }

    // Emit `send`, `throw` or `close` of the generator or coroutine that `attr`
    // reads the method of.
    pub(super) fn generator_method(
        &mut self,
        attr: &ExprAttribute,
        args: &[Expr],
        inferred: RustType,
        kind: &str,
    ) -> Result<Typed> {
        let result = self.resumption(attr, args, kind)?;
        if attr.attr.as_str() == "close" && inferred == RustType::None {
            return Ok((quote!(({ #result; })), inferred));
        }
        expr::checked(result, inferred)
    }

    // Emit a call that resumes a generator or a coroutine, which `kind` names in
    // a rejection.
    pub(super) fn resumption(
        &mut self,
        attr: &ExprAttribute,
        args: &[Expr],
        kind: &str,
    ) -> Result<TokenStream> {
        let (resumed, ty) = self.borrowed(&attr.value)?;
        let method = attr.attr.as_str();
        let check = (ty == RustType::Generator).then(|| quote!(resumed.has_method(#method)?;));
        let resume = match (method, args) {
            ("send", [value]) => {
                let value = self.boxed(value)?;
                quote!(resumed.send(#value)?)
            }
            ("throw", [exception]) => {
                let (setup, exception) = self.thrown(exception)?;
                let throw = if self.python() < HirPythonVersion::PY312 {
                    quote!(throw_replacing_stop)
                } else {
                    quote!(throw)
                };
                quote!(#setup resumed.#throw(#exception)?)
            }
            ("close", []) => quote!(resumed.close()?),
            _ => return Err(coroutines::unknown_method(attr, &attr.attr, kind)),
        };
        Ok(quote!(({
            let resumed = &#resumed;
            #check
            #resume
        })))
    }

    // The statements that evaluate the argument of a call of `throw`, and the
    // exception, which the second part creates if the argument is a class. As in
    // CPython, the call holds an exception that it gets until it ends, but not
    // one that it creates.
    pub(super) fn thrown(&mut self, exception: &Expr) -> Result<(TokenStream, TokenStream)> {
        if self.reads_class(exception) {
            let value = self.boxed(exception)?;
            // The generator receives what creating the exception raises, but not
            // what reading its class raises.
            return Ok((
                quote!(let exception = #value;),
                quote!(exception.raised().unwrap_or_else(|error| error)),
            ));
        }
        let made = self.exception(exception)?;
        let creates =
            self.names_group(exception) || matches!(self.class_of(exception)?, Some((_, true)));
        // The generator receives what creating the exception raises.
        Ok(if creates {
            let create = quote!((|| -> rt::Result<_> { Ok(#made) })());
            (
                TokenStream::new(),
                quote!(#create.unwrap_or_else(|error| error)),
            )
        } else {
            (
                quote!(let exception = #made.shared();),
                quote!(exception.clone()),
            )
        })
    }

    // The value that an assignment gives a variable with `annotation`. ty knows
    // no type for the `value` of a `StopIteration`, so the conversion to the
    // declared type checks it.
    pub(super) fn annotated(&mut self, value: &Expr, annotation: &Expr) -> Result<Typed> {
        if let Expr::Attribute(attr) = value
            && let Some((exception, Attribute::Value)) = self.exception_attribute(attr)?
        {
            let (value, _) = exceptions::read(&exception, Attribute::Value);
            let admitted = self.admitted(annotation);
            return expr::conforming(value, self.ty(annotation)?, admitted.as_ref());
        }
        self.expr(value)
    }
}
