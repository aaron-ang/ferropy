//! The builtins that yield items as the consumer asks for them: `enumerate`,
//! `zip`, `map` and `filter`. Their result is a generator that holds the
//! passes over their iterables and the function that `map` and `filter` call.

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, Keyword};
use ruff_text_size::Ranged;

use super::expr::{self, Typed};
use super::operands::Operand;
use super::{Emitter, Unsupported};
use crate::analysis::{self, dunder::Dunder};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // Emit a call of one of the lazy builtins. Python evaluates the arguments,
    // then the keywords, and then each builtin calls `iter` on its iterables
    // in order. `enumerate` converts its start after the `iter` call, since an
    // `__index__` can run code.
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
        match name {
            "enumerate" => {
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
                self.enumerate(iterable, start)
            }
            "zip" => {
                let strict = Self::strict_keyword(keywords, &unsupported)?;
                self.zip(args, strict)
            }
            "map" => {
                let strict = Self::strict_keyword(keywords, &unsupported)?;
                let Some((function, iterables)) = args.split_first() else {
                    return Err(unsupported());
                };
                self.map(function, iterables, strict)
            }
            "filter" => match (args, keywords) {
                ([function, iterable], []) => self.filter(function, iterable),
                _ => Err(unsupported()),
            },
            "reversed" => match (args, keywords) {
                ([iterable], []) => self.reversed(iterable),
                _ => Err(unsupported()),
            },
            _ => Err(unsupported()),
        }
    }

    // The value of `strict`, the only keyword that `zip` and `map` take.
    fn strict_keyword<'k>(
        keywords: &'k [Keyword],
        unsupported: &impl Fn() -> anyhow::Error,
    ) -> Result<Option<&'k Expr>> {
        let mut strict = None;
        for keyword in keywords {
            match &keyword.arg {
                Some(arg) if arg.as_str() == "strict" && strict.is_none() => {
                    strict = Some(&keyword.value);
                }
                _ => return Err(unsupported()),
            }
        }
        Ok(strict)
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

    // Emit `zip(iterables..., strict=strict)`.
    fn zip(&mut self, args: &[Expr], strict: Option<&Expr>) -> Result<Typed> {
        let (binds, passes) = self.passes(args)?;
        let (strict_bind, strict_read) = self.strict_read(strict)?;
        Ok((
            quote!({
                #binds
                #strict_bind
                let strict = #strict_read;
                let passes: Vec<rt::Generator> = #passes;
                rt::lazy::zip(passes, strict)
            }),
            RustType::Generator,
        ))
    }

    // Emit `map(function, *iterables, strict=strict)`, which evaluates the
    // function before the iterables.
    fn map(&mut self, function: &Expr, iterables: &[Expr], strict: Option<&Expr>) -> Result<Typed> {
        let arity = iterables.len();
        let function = self.callable(function, arity)?;
        let (binds, passes) = self.passes(iterables)?;
        let (strict_bind, strict_read) = self.strict_read(strict)?;
        Ok((
            quote!({
                let function: rt::lazy::Callable = #function;
                #binds
                #strict_bind
                let strict = #strict_read;
                let passes: Vec<rt::Generator> = #passes;
                rt::lazy::map(function, passes, strict)?
            }),
            RustType::Generator,
        ))
    }

    // Emit `filter(function, iterable)`, where `None` keeps the true items.
    fn filter(&mut self, function: &Expr, iterable: &Expr) -> Result<Typed> {
        let function = if matches!(function, Expr::NoneLiteral(_)) {
            quote!(None)
        } else {
            let callable = self.callable(function, 1)?;
            quote!(Some(#callable))
        };
        let name = format_ident!("part0");
        let (value, source) = self.iterable_source(iterable, &name, true)?;
        Ok((
            quote!({
                let function: Option<rt::lazy::Callable> = #function;
                let #name = #value;
                let pass = #source.pass()?;
                rt::lazy::filter(function, pass)
            }),
            RustType::Generator,
        ))
    }

    // Emit `reversed(iterable)`. A range and a dict view keep their operands,
    // and the runtime reads any other value by its type.
    fn reversed(&mut self, iterable: &Expr) -> Result<Typed> {
        if let Expr::Call(call) = iterable
            && analysis::builtin(&self.model, &call.func, "range")
        {
            let (bindings, start, end, step) = self.range_parts(call)?;
            return Ok((
                quote!({
                    #(#bindings)*
                    rt::lazy::reversed_range(#start, #end, #step)
                }),
                RustType::Generator,
            ));
        }
        if let Expr::Call(_) = iterable
            && let Some((_, dict, view)) = self.dict_view(iterable)?
        {
            let view = format_ident!("{view}");
            let code = quote!(rt::lazy::reversed_view(&#dict, rt::View::#view));
            return Ok((code, RustType::Generator));
        }
        let (code, ty) = self.expr(iterable)?;
        // `reversed` returns what the object's `__reversed__` returns, so an
        // object whose class has one keeps that type.
        if let RustType::Object(class) = ty
            && self
                .classes
                .defined(class.index, Dunder::Reversed)
                .is_some()
        {
            let range = iterable.range();
            let (call, returned) = self.dispatch(
                range.start(),
                &quote!(target),
                class,
                |scope, concrete, handle| {
                    let method = scope.method_call(
                        range,
                        Dunder::Reversed,
                        concrete,
                        &handle,
                        Vec::new(),
                    )?;
                    match method {
                        Some(called) => Ok(called),
                        None => scope.undeclared_class(&range, RustType::Generator),
                    }
                },
            )?;
            return Ok((quote!({ let target = #code; #call }), returned));
        }
        match ty {
            RustType::List
            | RustType::Tuple
            | RustType::String
            | RustType::Bytes
            | RustType::Dict
            | RustType::Value
            | RustType::Object(_) => {
                let value = expr::boxed((code, ty));
                Ok((quote!(rt::lazy::reversed(#value)?), RustType::Generator))
            }
            _ => Err(Unsupported::error(
                &iterable.range(),
                "unsupported-operation",
                "`reversed` of a value whose type the emitter cannot reverse",
                false,
            )),
        }
    }

    // Emit the binds of the iterables that a call passes and the expression
    // that makes their passes, which `iter` starts in order. A starred
    // argument spreads into the items that it gives.
    fn passes(&mut self, args: &[Expr]) -> Result<(TokenStream, TokenStream)> {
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
        Ok((
            quote!(#(#binds)*),
            quote!({
                let mut passes = Vec::new();
                #(#sources)*
                passes
            }),
        ))
    }

    // Emit the bind and the read of the `strict` keyword's truth, which
    // `zip` and `map` read before they call `iter`.
    fn strict_read(&mut self, strict: Option<&Expr>) -> Result<(TokenStream, TokenStream)> {
        Ok(match strict {
            Some(strict) => {
                let (code, ty) = self.expr(strict)?;
                let truth = self.truth_of(strict.range(), &quote!(strict_value), ty)?;
                (quote!(let strict_value = #code;), truth)
            }
            None => (TokenStream::new(), quote!(false)),
        })
    }

    // Emit the function that a `map` or `filter` call applies to items, as a
    // boxed `Callable` over the items of its `arity` passes.
    fn callable(&mut self, function: &Expr, arity: usize) -> Result<TokenStream> {
        if self.builtin_function(function) {
            if arity == 0 {
                return Err(Unsupported::error(
                    function,
                    "unsupported-operation",
                    "a builtin function that takes no iterable",
                    false,
                ));
            }
            let args = (0..arity)
                .map(|index| (quote!(args[#index].clone()), RustType::Value))
                .collect();
            let value = self.builtin_value(function, args, RustType::Value)?;
            let value = expr::boxed(value);
            return Ok(quote!(Box::new(|args: &mut [Value]| -> rt::Result<Value> { Ok(#value) })));
        }
        let value = match self.function_value(function)? {
            Some(value) => value,
            None => self.expr(function)?,
        };
        let (code, RustType::Function) = value else {
            return Err(Unsupported::error(
                function,
                "unsupported-operation",
                "a function that is not a value the emitter can call",
                false,
            ));
        };
        Ok(quote!({
            let function = (#code).clone();
            Box::new(move |args: &mut [Value]| function.call(args))
        }))
    }
}

// Push the pass over each item of a starred argument, which is a value.
fn value_passes(items: &Ident) -> TokenStream {
    quote!(for item in #items {
        passes.push(rt::Source::from_value(item)?.pass()?);
    })
}
