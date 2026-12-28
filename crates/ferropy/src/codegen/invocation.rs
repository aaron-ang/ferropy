//! Call the program's functions with the arguments that the source gives.

use std::mem;

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall};
use ruff_text_size::{Ranged, TextSize};

use super::{
    Emitter, Mismatch, Signature, Unsupported, classes,
    expr::{self, Typed},
    state::Kind,
    stmt,
};
use crate::analysis;

use super::functions::{boundary, held};
use super::unpacking::unpacks;
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // The parameter each argument binds, in the order Python evaluates the
    // arguments, and which parameters the call gives. The first `captured`
    // parameters take no argument, and the positional arguments from the
    // first starred one on have no known parameter.
    pub(super) fn bind_arguments<'c>(
        &self,
        call: &'c ExprCall,
        sig: &Signature,
        name: &str,
        captured: usize,
    ) -> Result<(Bound<'c>, Vec<bool>)> {
        let invalid = || {
            Mismatch::error(format!(
                "{}: invalid call to {name}",
                self.location(call.start())
            ))
        };
        let positions = sig.positions().max(captured);
        let variadic = sig.variadic(Kind::Variadic);
        let keywords = sig.variadic(Kind::Keywords);
        let mut bound = Vec::with_capacity(call.arguments.len());
        let leading = call.arguments.args.iter();
        for (index, arg) in (captured..).zip(leading.take_while(|arg| !arg.is_starred_expr())) {
            let index = if index < positions {
                index
            } else {
                variadic.ok_or_else(invalid)?
            };
            bound.push((index, arg));
        }
        for keyword in &call.arguments.keywords {
            let Some(arg) = &keyword.arg else {
                continue;
            };
            let index = sig.keyword(arg).or(keywords).ok_or_else(invalid)?;
            bound.push((index, &keyword.value));
        }
        let mut given = vec![false; sig.params.len()];
        given[..captured].fill(true);
        for &(index, _) in &bound {
            let again = mem::replace(&mut given[index], true);
            if again && Some(index) != variadic && Some(index) != keywords {
                return Err(invalid());
            }
        }
        // An unpacked argument can pass any parameter, which binding checks
        // when the call runs.
        if !unpacks(call)
            && given
                .iter()
                .zip(&sig.defaults)
                .zip(&sig.names)
                .any(|((given, default), name)| {
                    let collects = matches!(name, Some((_, Kind::Variadic | Kind::Keywords)));
                    !given && default.is_none() && !collects
                })
        {
            return Err(invalid());
        }
        Ok((bound, given))
    }

    // Call a first-party function, filling in defaults for missing arguments.
    pub(super) fn invoke(&mut self, call: &ExprCall, sig: Signature, name: &str) -> Result<Typed> {
        self.invoke_on(call, sig, name, &Receiver::None)
    }

    // Call a function that takes `receiver` before the arguments.
    pub(super) fn invoke_on(
        &mut self,
        call: &ExprCall,
        mut sig: Signature,
        name: &str,
        receiver: &Receiver,
    ) -> Result<Typed> {
        let captured = sig.captures.len() + usize::from(!matches!(receiver, Receiver::None));
        let binding = self.bind_arguments(call, &sig, name, captured)?;
        if unpacks(call) {
            return self.invoke_unpacking(call, sig, &binding, receiver, false);
        }
        let (bound, given) = binding;
        // Arguments that run out of parameter order go to temporaries first,
        // unless they are stable.
        let ordered = bound
            .iter()
            .filter(|(_, arg)| !self.stable(arg))
            .is_sorted_by_key(|&(index, _)| index);
        let mut temporaries = Vec::new();
        let mut arguments = self.capture_arguments(&mut sig, call.start())?;
        let mut reachable = vec![true; sig.params.len()];
        let mut sources = vec![None; sig.params.len()];
        let mut emitted = Vec::new();
        let (mut positional, mut keywords) = (Vec::new(), Vec::new());
        let mut passed = Vec::new();
        match receiver {
            Receiver::Object(object, value) => {
                let value = self.receiver(&sig, object, value.clone())?;
                emitted.push((captured - 1, *object, TokenStream::new(), value));
            }
            Receiver::This(value) => {
                arguments[captured - 1] = Some((call.start(), value.clone()));
            }
            Receiver::None | Receiver::New(_) => {}
        }
        for &(index, arg) in &bound {
            if let Some((_, Kind::Variadic | Kind::Keywords)) = sig.names[index] {
                let value = (self.collected(arg)?, RustType::Value);
                emitted.push((index, arg, TokenStream::new(), value));
                continue;
            }
            sources[index] = Some(arg);
            if analysis::unreachable(&self.model, arg.range()) {
                reachable[index] = false;
                arguments[index] = Some((arg.start(), (quote!(unreachable!()), sig.params[index])));
                continue;
            }
            let (setup, value) = self.argument(&sig, index, arg)?;
            emitted.push((index, arg, setup, value));
        }
        // A function's setup runs where the code passes it, so the arguments
        // around it go to temporaries in order too.
        // An object exists only once its arguments have run.
        let staged = !ordered
            || matches!(receiver, Receiver::New(_))
            || emitted.iter().any(|(_, _, setup, _)| !setup.is_empty());
        for (position, (index, arg, setup, mut value)) in emitted.into_iter().enumerate() {
            temporaries.push(setup);
            let kind = sig.names[index].as_ref().map(|&(_, kind)| kind);
            if staged && !self.stable(arg) {
                let temporary = match kind {
                    Some(Kind::Variadic | Kind::Keywords) => format_ident!("v{position}"),
                    _ => format_ident!("a{index}"),
                };
                let code = stmt::ungroup(value.0);
                temporaries.push(quote!(let #temporary = #code;));
                value.0 = quote!(#temporary);
            }
            if let &Receiver::New(class) = receiver {
                passed.extend(self.kept(call, class, arg, &value)?);
            }
            match kind {
                Some(Kind::Variadic) => positional.push(value.0),
                Some(Kind::Keywords) => keywords.push(keyword_item(call, arg, &value.0)),
                _ => arguments[index] = Some((arg.start(), value)),
            }
        }
        collect(&sig, call.start(), &positional, &keywords, &mut arguments);
        for (index, given) in given.iter().enumerate() {
            if !given && sig.defaults[index].is_some() {
                arguments[index] = Some((call.start(), self.fallback(&sig, index, call.start())?));
            }
        }
        if let &Receiver::New(class) = receiver {
            temporaries.push(created(class));
            temporaries.push(self.created_with(class, &passed, false));
            let (code, object) = self.built(call, class, sig, arguments, &reachable, &sources)?;
            return Ok((quote!(({ #(#temporaries)* #code })), object));
        }
        let call = self.call_copy(sig, arguments, &reachable, &sources)?;
        Ok(if temporaries.iter().all(TokenStream::is_empty) {
            call
        } else {
            let (code, ty) = call;
            (quote!(({ #(#temporaries)* #code })), ty)
        })
    }

    // The object a method call passes first, which `value` borrows when a
    // local holds it.
    pub(super) fn receiver(
        &mut self,
        sig: &Signature,
        object: &Expr,
        value: Typed,
    ) -> Result<Typed> {
        if sig.borrowed[sig.captures.len()] || !object.is_name_expr() {
            Ok(value)
        } else {
            self.expr(object)
        }
    }

    // A copy of the argument `arg` for the `args` of a new object of `class`,
    // if it is an exception that keeps the argument.
    pub(super) fn kept(
        &mut self,
        call: &ExprCall,
        class: usize,
        arg: &Expr,
        (value, ty): &Typed,
    ) -> Result<Option<TokenStream>> {
        let mut positional = call.arguments.args.iter();
        if self.classes.exceptions(class).is_empty()
            || !positional.any(|other| other.range() == arg.range())
        {
            return Ok(None);
        }
        Ok(Some(if self.stable(arg) {
            self.boxed(arg)?
        } else {
            expr::boxed((quote!(#value.clone()), *ty))
        }))
    }

    // Pass the object of `class` that `created` holds to its `__init__`,
    // `sig`, before `arguments`.
    pub(super) fn built(
        &mut self,
        call: &ExprCall,
        class: usize,
        sig: Signature,
        mut arguments: Vec<Option<(TextSize, Typed)>>,
        reachable: &[bool],
        sources: &[Option<&Expr>],
    ) -> Result<Typed> {
        let object = self.program.classes.exact(class);
        let first = sig.captures.len();
        let passed = if sig.borrowed[first] {
            quote!(object)
        } else {
            quote!(object.clone())
        };
        arguments[first] = Some((call.start(), (passed, object)));
        let (code, _) = self.call_copy(sig, arguments, reachable, sources)?;
        Ok((quote!(#code; object), object))
    }

    // Evaluate the argument for parameter `index`, after the statements
    // that must run first.
    pub(super) fn argument(
        &mut self,
        sig: &Signature,
        index: usize,
        arg: &Expr,
    ) -> Result<(TokenStream, Typed)> {
        Ok(match sig.params[index] {
            RustType::Callable(callable) => {
                let (setup, function) = self.function_argument(arg, callable)?;
                (setup, (function, sig.params[index]))
            }
            RustType::Iterable => (TokenStream::new(), self.iterable(arg)?),
            RustType::Function if self.builtin_function(arg) => {
                (TokenStream::new(), self.expr(arg)?)
            }
            // Classes, `range` objects and dict views have no representation,
            // and ty passes one only to a type variable.
            _ if self.ty(arg).is_err() => return Err(unrepresented(arg)),
            _ if sig.borrowed[index] => (TokenStream::new(), self.borrowed(arg)?),
            _ => (TokenStream::new(), self.expr(arg)?),
        })
    }

    // Evaluate an argument that the call collects or binds as a tagged value.
    pub(super) fn collected(&mut self, arg: &Expr) -> Result<TokenStream> {
        if !analysis::unreachable(&self.model, arg.range())
            && matches!(
                self.ty(arg),
                Err(_) | Ok(RustType::Generator | RustType::Iterable)
            )
        {
            return Err(Unsupported::error(
                arg,
                "unsupported-operation",
                "passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument",
                true,
            ));
        }
        self.boxed(arg)
    }

    // Evaluate a value for an `Iterable` parameter or return. A `range` and
    // a dict view have no representation of their own, so they become
    // iterables where the code passes or returns them.
    pub(super) fn iterable(&mut self, arg: &Expr) -> Result<Typed> {
        if let Expr::Call(call) = arg
            && analysis::builtin(&self.model, &call.func, "range")
        {
            let range = self.range(call)?;
            return Ok((quote!(rt::Iterable::from(#range)), RustType::Iterable));
        }
        if let Expr::Call(_) = arg
            && let Some((_, dict, view)) = self.dict_view(arg)?
        {
            let view = format_ident!("{view}");
            let iterable = quote!(rt::Iterable::view(#dict.clone(), rt::View::#view));
            return Ok((iterable, RustType::Iterable));
        }
        self.expr(arg)
    }

    // Call the copy of `sig` that takes `arguments`, one for each parameter.
    // `sources` holds the expression of each argument that has one.
    pub(super) fn call_copy(
        &mut self,
        mut sig: Signature,
        arguments: Vec<Option<(TextSize, Typed)>>,
        reachable: &[bool],
        sources: &[Option<&Expr>],
    ) -> Result<Typed> {
        // Choose a copy before converting any argument. A later argument
        // can require the wide copy, which takes every parameter wide.
        let mut wide = false;
        for (index, argument) in arguments.iter().enumerate() {
            let (Some((_, (_, found))), true) = (argument, reachable[index]) else {
                continue;
            };
            let ty = sig.params[index];
            if *found == RustType::Function && held(ty) != ty {
                self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = *found);
                sig.params[index] = *found;
                continue;
            }
            let target = boundary(ty);
            if target != ty && ty.join(*found) != ty {
                if self.wide_body {
                    wide = true;
                } else {
                    self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = target);
                    sig.params[index] = target;
                }
            }
        }
        if wide {
            // Wide library calls must not change the exact signature, even
            // for recursive calls or helpers emitted earlier in another module.
            if !sig.needs_wide {
                self.update_signature(sig.module, &sig.name, |sig| sig.needs_wide = true);
            }
            for ty in &mut sig.params {
                *ty = boundary(*ty);
            }
            sig.returns = boundary(sig.returns);
        }
        let mut values = Vec::with_capacity(sig.params.len());
        for (index, (argument, &ty)) in arguments.into_iter().zip(&sig.params).enumerate() {
            let (at, value) = argument.expect("every parameter has an argument or a default");
            let value = match sources.get(index).copied().flatten() {
                Some(arg @ Expr::Name(name))
                    if sig.borrowed[index] && value.1 != ty && self.stored(name).is_some() =>
                {
                    self.expr(arg)?
                }
                _ => value,
            };
            let value = self.converted(value, ty, at)?;
            values.push(if sig.borrowed[index] {
                quote!(&#value)
            } else {
                value
            });
        }
        let id = sig.path(self.shared, self.module, wide);
        Ok((quote!(#id(#(#values),*)?), sig.returns))
    }
}

// What a call passes before its arguments.
pub(super) enum Receiver<'e> {
    None,
    // The object whose method the code calls, with its value.
    Object(&'e Expr, Typed),
    // The object that the method being emitted runs for.
    This(Typed),
    // A new object of this class, which `__init__` receives.
    New(usize),
}

pub(super) fn created(class: usize) -> TokenStream {
    let new = classes::new(class);
    quote!(let object = #new;)
}

// The name of the keyword argument with the value `arg`.
fn keyword_name<'c>(call: &'c ExprCall, arg: &Expr) -> &'c str {
    call.arguments
        .keywords
        .iter()
        .find(|keyword| keyword.value.range() == arg.range())
        .and_then(|keyword| keyword.arg.as_deref())
        .expect("a named keyword passes the argument")
}

// The item that a keyword argument adds to `**kwargs`.
pub(super) fn keyword_item(call: &ExprCall, arg: &Expr, value: &TokenStream) -> TokenStream {
    let name = keyword_name(call, arg);
    quote!((Value::Str(#name.to_owned()), #value))
}

// Pass `positional` and `keywords` to the parameters of `sig` that collect
// the arguments which no other parameter takes.
pub(super) fn collect(
    sig: &Signature,
    at: TextSize,
    positional: &[TokenStream],
    keywords: &[TokenStream],
    arguments: &mut [Option<(TextSize, Typed)>],
) {
    if let Some(index) = sig.variadic(Kind::Variadic) {
        let tuple = quote!(PyTuple::new(vec![#(#positional),*]));
        arguments[index] = Some((at, (tuple, RustType::Tuple)));
    }
    if let Some(index) = sig.variadic(Kind::Keywords) {
        let dict = quote!(PyDict::from_pairs(vec![#(#keywords),*])?);
        arguments[index] = Some((at, (dict, RustType::Dict)));
    }
}

// Arguments with the index of the parameter each binds.
pub(super) type Bound<'c> = Vec<(usize, &'c Expr)>;

// The arguments that bind, and whether each parameter got one.
pub(super) type Binding<'c> = (Bound<'c>, Vec<bool>);

// Reject the value that `at` passes for a type variable.
pub(super) fn unrepresented(at: &impl Ranged) -> anyhow::Error {
    Unsupported::error(
        at,
        "unsupported-operation",
        "type variable or `object` that stands for a class, a generator, a `range` or a dict view",
        false,
    )
}
