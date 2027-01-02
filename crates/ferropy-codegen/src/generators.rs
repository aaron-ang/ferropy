//! Emit what a generator's body and the code that drives it hand to each other.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;

use super::{
    Emitter, coroutines, exceptions,
    expr::{self, Typed},
    operands::Operand,
    stmt::ungroup,
};
use ferropy_hir::ops::HirPythonVersion;
use ferropy_hir::query::{ExceptionAttribute as Attribute, TypedNode};
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::Spanned;

impl Emitter<'_> {
    pub(super) fn yield_item(&mut self, value: Option<&Operand>) -> Result<()> {
        let item = self.yielded(value)?;
        self.yield_value(&item, self.produces);
        Ok(())
    }

    // The tagged item that a `yield` hands to the consumer.
    fn yielded(&mut self, value: Option<&Operand>) -> Result<TokenStream> {
        match value {
            Some(value) => Ok(ungroup(self.boxed_operand(value)?)),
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

    pub(super) fn yield_from(&mut self, value: &Operand) -> Result<()> {
        let delegate = self.delegate(value)?;
        self.push(quote!(let items = #delegate; yields.all(items).await?;));
        Ok(())
    }

    // The iterable whose items a `yield from` hands to the consumer.
    fn delegate(&mut self, value: &Operand) -> Result<TokenStream> {
        let iterable = self.iterable_operand(value)?;
        self.converted(iterable, RustType::Iterable, value.start())
    }

    // The value of a `yield`, which is what the consumer sends. A generator
    // whose annotation leaves out `None` still receives it from `next`, which
    // the conversion rejects.
    pub(super) fn sent(
        &mut self,
        node: impl Into<TypedNode> + Copy,
        value: Option<&Operand>,
        inferred: RustType,
    ) -> Result<Typed> {
        let item = self.yielded(value)?;
        let hand = if self.produces {
            quote!(produced)
        } else {
            quote!(sent)
        };
        let value = quote!(({ let item = #item; yields.#hand(item).await? }));
        self.resumed(value, node, inferred)
    }

    // The value of a `yield from`, which is what the subgenerator returns.
    pub(super) fn delegated(
        &mut self,
        node: impl Into<TypedNode> + Copy,
        value: &Operand,
        inferred: RustType,
    ) -> Result<Typed> {
        let delegate = self.delegate(value)?;
        let value = quote!(({ let items = #delegate; yields.all(items).await? }));
        self.resumed(value, node, inferred)
    }

    // Unbox the value with which the body goes on. Only `None` can be there
    // against its declared type, so a type with `None` needs no check.
    pub(super) fn resumed(
        &self,
        value: TokenStream,
        node: impl Into<TypedNode> + Copy,
        inferred: RustType,
    ) -> Result<Typed> {
        let admitted = self
            .frontend
            .admitted(self.ctx(), node.into(), true)
            .map(expr::render_admitted);
        expr::conforming(value, inferred, admitted.as_ref())
    }

    // Emit `send`, `throw` or `close` of the generator or coroutine.
    pub(super) fn generator_method(
        &mut self,
        attr_node: &impl Spanned,
        receiver: &Operand,
        method: &str,
        args: &[Operand],
        inferred: RustType,
        kind: &str,
    ) -> Result<Typed> {
        let result = self.resumption(attr_node, receiver, method, args, kind)?;
        if method == "close" && inferred == RustType::None {
            return Ok((quote!(({ #result; })), inferred));
        }
        expr::checked(result, inferred)
    }

    // Emit a call that resumes a generator or a coroutine, which `kind` names in
    // a rejection.
    pub(super) fn resumption(
        &mut self,
        attr_node: &impl Spanned,
        receiver: &Operand,
        method: &str,
        args: &[Operand],
        kind: &str,
    ) -> Result<TokenStream> {
        let (resumed, ty) = self.borrowed_operand(receiver)?;
        let check = (ty == RustType::Generator).then(|| quote!(resumed.has_method(#method)?;));
        let resume = match (method, args) {
            ("send", [value]) => {
                let value = self.boxed_operand(value)?;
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
            _ => return Err(coroutines::unknown_method(attr_node, method, kind)),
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
    pub(super) fn thrown(&mut self, exception: &Operand) -> Result<(TokenStream, TokenStream)> {
        if self.reads_class_operand(exception) {
            let value = self.boxed_operand(exception)?;
            // The generator receives what creating the exception raises, but not
            // what reading its class raises.
            return Ok((
                quote!(let exception = #value;),
                quote!(exception.raised().unwrap_or_else(|error| error)),
            ));
        }
        let made = self.exception_operand(exception)?;
        let creates = self.names_group_operand(exception)
            || matches!(self.class_of_operand(exception)?, Some((_, true)));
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
    pub(super) fn annotated(&mut self, value: &Operand, annotation: &Operand) -> Result<Typed> {
        if let Some((exception, Attribute::Value)) = self.exception_attribute_operand(value)? {
            let (value, _) = exceptions::read(&exception, Attribute::Value);
            let admitted = self.admitted_operand(annotation);
            return expr::conforming(value, self.operand_type(annotation)?, admitted.as_ref());
        }
        self.value_operand(value)
    }
}
