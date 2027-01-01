//! The builtins that yield items as the consumer asks for them: `enumerate`,
//! `zip`, `map`, `filter` and `reversed`. Their result is a generator that holds the
//! passes over their iterables and the function that `map` and `filter` call.

use std::slice;

use crate::hir::span::Spanned;
use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::arguments::KeywordArg;
use super::expr::{self, Typed};
use super::operands::Operand;
use super::{Emitter, Unsupported, enums, iteration};
use crate::analysis::dunder::Dunder;
use crate::hir::nodes::{CallNode, ExprNode};
use crate::hir::resolve::Form;
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // Emit a call of one of the lazy builtins. Python evaluates the arguments,
    // then the keywords, and then each builtin calls `iter` on its iterables
    // in order. `enumerate` converts its start before the `iter` call, since an
    // `__index__` can run code.
    pub(super) fn lazy_builtin(
        &mut self,
        node: &impl Spanned,
        args: &[Operand],
        keywords: &[KeywordArg<'_>],
        name: &str,
    ) -> Result<Typed> {
        let unsupported =
            || Unsupported::operation(&node.range(), format!("`{name}` with these arguments"));
        match name {
            "enumerate" => {
                let positional = ["iterable", "start"].into_iter().zip(args);
                let named = keywords.iter().filter_map(|keyword| {
                    let name = keyword.name?;
                    Some((name, &keyword.value))
                });
                self.enumerate(positional.chain(named))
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
            "iter" => match args {
                [function, sentinel] => self.calling(function, sentinel),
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
        keywords: &'k [KeywordArg<'k>],
        unsupported: &impl Fn() -> anyhow::Error,
    ) -> Result<Option<&'k Operand<'k>>> {
        let mut strict = None;
        for keyword in keywords {
            match keyword.name {
                Some("strict") if strict.is_none() => {
                    strict = Some(&keyword.value);
                }
                _ => return Err(unsupported()),
            }
        }
        Ok(strict)
    }

    // Emit `enumerate(iterable, start)` from its arguments in the order in
    // which the call names them.
    fn enumerate<'e>(
        &mut self,
        args: impl Iterator<Item = (&'e str, &'e Operand<'e>)>,
    ) -> Result<Typed> {
        let name = format_ident!("part0");
        let mut binds = TokenStream::new();
        let mut source = TokenStream::new();
        let mut start = quote!(PyInt::from(0));
        for (parameter, arg) in args {
            if parameter == "iterable" {
                let (value, found) = self.iterable_source_operand(arg, &name, true)?;
                binds.extend(quote!(let #name = #value;));
                source = found;
            } else {
                let (code, ty) = self.value_operand(arg)?;
                binds.extend(quote!(let start_value = #code;));
                let operand = Operand::Value((quote!(start_value), ty), arg.start());
                start = self.integer_operand(&operand)?;
            }
        }
        Ok((
            quote!({
                #binds
                let start = #start;
                rt::lazy::enumerate(#source.pass()?, start)
            }),
            RustType::Generator,
        ))
    }

    // Emit `zip(iterables..., strict=strict)`.
    fn zip(&mut self, args: &[Operand], strict: Option<&Operand>) -> Result<Typed> {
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
    fn map(
        &mut self,
        function: &Operand,
        iterables: &[Operand],
        strict: Option<&Operand>,
    ) -> Result<Typed> {
        if iterables.is_empty() && self.builtin_function_operand(function) {
            return Err(Unsupported::operation(
                &function.range(),
                "a builtin function that takes no iterable",
            ));
        }
        let function = self.callable(function, iterables)?;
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

    // Emit `iter(function, sentinel)`, which calls the function without
    // arguments for each item.
    fn calling(&mut self, function: &Operand, sentinel: &Operand) -> Result<Typed> {
        let function = self.callable(function, &[])?;
        let sentinel = self.boxed_operand(sentinel)?;
        Ok((
            quote!({
                let function: rt::lazy::Callable = #function;
                rt::lazy::calling(function, #sentinel)
            }),
            RustType::Generator,
        ))
    }

    // Emit `filter(function, iterable)`, where `None` keeps the true items.
    fn filter(&mut self, function: &Operand, iterable: &Operand) -> Result<Typed> {
        let function = if function.is_none_literal() {
            quote!(None)
        } else {
            let callable = self.callable(function, slice::from_ref(iterable))?;
            quote!(Some(#callable))
        };
        let name = format_ident!("part0");
        let (value, source) = self.iterable_source_operand(iterable, &name, true)?;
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
    fn reversed(&mut self, iterable: &Operand) -> Result<Typed> {
        match self.operand_form(iterable) {
            Form::Range(call) => {
                let (sequence, start, end, step) =
                    self.range_parts(super::operands::CallSite(CallNode::from_ast(call)))?;
                let code = sequence.block(quote!(rt::lazy::reversed_range(#start, #end, #step)));
                return Ok((code, RustType::Generator));
            }
            Form::View(dict, method) => {
                let (dict, _) = self.borrowed(dict)?;
                let view = iteration::view(method);
                let code = quote!(rt::lazy::reversed_view(&#dict, #view));
                return Ok((code, RustType::Generator));
            }
            Form::Members(_) | Form::Generator(_) | Form::Value => {}
        }
        let (code, ty) = match self.operand_form(iterable) {
            Form::Members(class) => (
                self.enum_members(&Operand::Expr(ExprNode::from_ast(class)))?,
                RustType::Tuple,
            ),
            _ => self.value_operand(iterable)?,
        };
        // `reversed` returns what the object's `__reversed__` returns, so an
        // object whose class has one keeps that type.
        if let Some(receivers) = ty.receivers()
            && self.reverses_directly(receivers)
        {
            let range = iterable.range();
            let (call, returned) = self.dispatch(
                range.start(),
                &quote!(target),
                receivers,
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
            | RustType::Range
            | RustType::DictView
            | RustType::Value
            | RustType::Object(_)
            | RustType::Union(_) => {
                let value = expr::boxed((code, ty));
                Ok((quote!(rt::lazy::reversed(#value)?), RustType::Generator))
            }
            _ => Err(Unsupported::operation(
                &iterable.range(),
                "`reversed` of a value whose type the emitter cannot reverse",
            )),
        }
    }

    // Emit the binds of the iterables that a call passes and the expression
    // that makes their passes, which `iter` starts in order. A starred
    // argument spreads into the items that it gives.
    fn passes(&mut self, args: &[Operand]) -> Result<(TokenStream, TokenStream)> {
        let mut binds = Vec::new();
        let mut sources = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let name = format_ident!("part{index}");
            if let Some(inner) = arg.starred_inner() {
                let items = self.starred(&inner)?;
                binds.push(quote!(let #name = #items.starred()?;));
                sources.push(value_passes(&name));
            } else {
                let (value, source) = self.iterable_source_operand(arg, &name, true)?;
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
    fn strict_read(&mut self, strict: Option<&Operand>) -> Result<(TokenStream, TokenStream)> {
        Ok(match strict {
            Some(strict) => {
                let (code, ty) = self.value_operand(strict)?;
                let truth = self.truth_of(strict.range(), &quote!(strict_value), ty)?;
                (quote!(let strict_value = #code;), truth)
            }
            None => (TokenStream::new(), quote!(false)),
        })
    }

    // Emit the function that a `map` or `filter` call applies to items, as a
    // boxed `Callable` over an item of each of `iterables`. A builtin function
    // receives an item in the representation of its type, as in a call.
    fn callable(&mut self, function: &Operand, iterables: &[Operand]) -> Result<TokenStream> {
        // A starred argument can give several iterables.
        let single = matches!(iterables, [iterable] if !iterable.is_starred());
        if !single && self.may_hold_enum_operand(function) {
            return Err(Unsupported::planned(&function.range(), enums::HELD_CALL));
        }
        let method = self.builtin_method_target(function);
        if method.is_some()
            || self.builtin_function_operand(function) && !self.calls_as_class_operand(function)
        {
            let guard = self.library_guard_operand(function)?;
            let items = (0..iterables.len()).map(|index| quote!(args[#index].clone()));
            let value = if let Some(name) = self.ordering_function_operand(function) {
                let types = self.order_items_from_operands(iterables);
                self.ordering_value_operand(function, name, &items.collect::<Vec<_>>(), &types)?
            } else {
                let args = items
                    .zip(iterables)
                    .map(|(item, iterable)| expr::unbox(item, self.item_type_operand(iterable)))
                    .collect::<Result<_>>()?;
                if let Some((attr_range, receiver_operand, name)) = method {
                    let (setup, receiver) = self.held_receiver(&attr_range, &receiver_operand)?;
                    let python = self
                        .operand_python_type(&receiver_operand)
                        .unwrap_or_else(|| "object".to_owned());
                    let returns = RustType::Value;
                    let value =
                        self.builtin_method(&attr_range, receiver, &python, name, args, returns)?;
                    let value = expr::boxed(value);
                    return Ok(quote!({
                        #setup
                        Box::new(move |args: &mut [Value]| -> rt::Result<Value> { Ok(#value) })
                    }));
                }
                self.builtin_value_operand(function, args, RustType::Value)?
            };
            let value = expr::boxed(value);
            return Ok(quote!({
                #guard
                Box::new(|args: &mut [Value]| -> rt::Result<Value> { Ok(#value) })
            }));
        }
        let value = match self.function_value_operand(function)? {
            Some(value) => Some(value),
            // A class from outside the program has no representation.
            None if self.operand_type(function).is_err() => None,
            None => Some(self.value_operand(function)?),
        };
        let value = match value {
            Some((code, ty)) if ty == RustType::Value || ty.receivers().is_some() => {
                let function = self.converted((code, ty), RustType::Function, function.start())?;
                Some((function, RustType::Function))
            }
            value => value,
        };
        let Some((code, RustType::Function | RustType::Class)) = value else {
            return Err(Unsupported::operation(
                &function.range(),
                "a function that is not a value the emitter can call",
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
    quote!(for item in &#items {
        passes.push(rt::Source::from_value(item.clone())?.pass()?);
    })
}
