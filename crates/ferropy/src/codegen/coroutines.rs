//! Emit the calls of `async` functions.

use std::{collections::HashSet, mem, rc::Rc};

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAwait, ExprCall};
use ruff_text_size::Ranged;

use super::{
    Emitter, Signature, Unsupported,
    expr::{self, Typed},
    projection::Consumption,
    state::{Awaiting, Coroutine, FunctionKey},
};
use crate::hir::ops::HirPythonVersion;
use crate::{
    analysis::asynchronous::{self, Kind},
    rust_type::RustType,
};

// What an `await` gives.
enum Awaited {
    // The result of a body that ran in place.
    Result(Typed),
    // The tagged result of a coroutine or an object.
    Value(TokenStream),
}

impl Emitter<'_, '_> {
    /// Run the body of the function that `expr` calls as part of the one that
    /// awaits it, or await the value that the operand gives.
    pub(super) fn awaited(
        &mut self,
        expr: &ExprAwait,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let value = match self.awaited_operand(&expr.value, inferred, consumption)? {
            Awaited::Result(result) => return Ok(result),
            Awaited::Value(value) => value,
        };
        self.resumed(value, expr, inferred)
    }

    /// Await the operand of `expr` in a statement, which drops the result
    /// unchecked.
    pub(super) fn await_statement(
        &mut self,
        expr: &ExprAwait,
        inferred: RustType,
    ) -> Result<TokenStream> {
        let operand = self.awaited_operand(&expr.value, inferred, Consumption::Typed)?;
        let (Awaited::Result((code, _)) | Awaited::Value(code)) = operand;
        Ok(quote!(#code;))
    }

    fn awaited_operand(
        &mut self,
        operand: &Expr,
        result: RustType,
        consumption: Consumption,
    ) -> Result<Awaited> {
        if let Some(value) = self.async_operation(operand)? {
            return Ok(Awaited::Value(value));
        }
        if let Expr::Call(call) = operand
            && let Some(operation) = self
                .program
                .library_function(self.module, &call.func)
                .and_then(|function| function.operation)
        {
            let guard = self.library_guard(&call.func)?;
            let pos = super::operands::positional_args(&call.arguments.args);
            let kw = super::operands::keyword_args(&call.arguments.keywords);
            if let Some(value) =
                self.asyncio_awaited(call, operation, guard.as_ref(), &pos, &kw, result)?
            {
                return Ok(Awaited::Value(value));
            }
        }
        let ty = self.ty(operand)?;
        let (value, ty) = match operand {
            Expr::Call(call) if ty == RustType::Coroutine => {
                let awaiting = Awaiting {
                    result,
                    in_place: false,
                };
                let outer = self.awaiting.replace(awaiting);
                let called = self.emit_call(call, ty, consumption);
                let awaiting = mem::replace(&mut self.awaiting, outer);
                let called = called?;
                if awaiting.is_some_and(|awaiting| awaiting.in_place) {
                    return Ok(Awaited::Result(called));
                }
                called
            }
            _ if matches!(ty, RustType::Object(_) | RustType::Union(_)) => {
                let items = self.awaitable(operand)?;
                let value = quote!(({ let items = #items; yields.all(items).await? }));
                return Ok(Awaited::Value(value));
            }
            _ => self.expr(operand)?,
        };
        Ok(Awaited::Value(if ty == RustType::Coroutine {
            quote!(({ let coroutine = #value; yields.coroutine(coroutine).await? }))
        } else if ty == RustType::Future {
            quote!(({ let future = #value; yields.future(future).await? }))
        } else {
            let value = expr::boxed((value, ty));
            quote!(({ let value = #value; yields.awaitable(value).await? }))
        }))
    }

    // Await the call `operand` in place if it advances or ends an asynchronous
    // iterator, and give the tagged result.
    fn async_operation(&mut self, operand: &Expr) -> Result<Option<TokenStream>> {
        let environment = self.model.program_environment();
        let Expr::Call(call) = operand else {
            return Ok(None);
        };
        let Some(operation) = asynchronous::operation(&self.model, &environment, call) else {
            return Ok(None);
        };
        self.check_no_keywords(call)?;
        let iterator = self.boxed(operation.iterator)?;
        let arguments = operation.arguments;
        Ok(Some(match (operation.kind, arguments) {
            (Kind::Next, []) => {
                quote!(({ let iterator = #iterator; yields.anext(iterator).await? }))
            }
            (Kind::Next, [default]) => {
                let default = self.boxed(default)?;
                quote!(({
                    let iterator = #iterator;
                    let default = #default;
                    yields.anext_or(iterator, default).await?
                }))
            }
            (Kind::Send, [value]) => {
                let value = self.boxed(value)?;
                quote!(({
                    let generator = #iterator.async_generator()?;
                    let value = #value;
                    yields.asend(generator, value).await?
                }))
            }
            (Kind::Throw, [exception]) => {
                let (setup, exception) = self.thrown(exception)?;
                let throw = if self.python() < HirPythonVersion::PY312 {
                    quote!(athrow_replacing_stop)
                } else {
                    quote!(athrow)
                };
                quote!(({
                    let generator = #iterator.async_generator()?;
                    #setup
                    yields.#throw(generator, || #exception).await?
                }))
            }
            (Kind::Close, []) => quote!(({
                let generator = #iterator.async_generator()?;
                yields.aclose(generator).await?;
                Value::None
            })),
            _ => {
                let construct = "this call of a method of an asynchronous generator";
                return Err(Unsupported::operation(call, construct));
            }
        }))
    }

    /// Emit `aiter` of `iterable`, whose result has the type `inferred`.
    pub(super) fn aiter(&mut self, iterable: &Expr, inferred: RustType) -> Result<Typed> {
        let iterable = self.boxed(iterable)?;
        expr::checked(quote!(rt::aiter(#iterable)?), inferred)
    }

    /// Emit code in which no `await` takes the result of a call.
    pub(super) fn unawaited<T>(&mut self, emit: impl FnOnce(&mut Self) -> T) -> T {
        let outer = self.awaiting.take();
        let emitted = emit(self);
        self.awaiting = outer;
        emitted
    }

    /// The type that the program gives the result of the call just emitted,
    /// whose own type is `inferred`.
    pub(super) fn result_type(&self, inferred: RustType) -> RustType {
        let awaiting = self.awaiting.filter(|awaiting| awaiting.in_place);
        awaiting.map_or(inferred, |awaiting| awaiting.result)
    }

    // The generator that the `__await__` of the object `operand` gives.
    fn awaitable(&mut self, operand: &Expr) -> Result<TokenStream> {
        let object = self.borrowed(operand)?;
        let generator = self.object_await(operand.range(), object)?;
        self.converted(generator, RustType::Iterable, operand.start())
    }

    /// Call the `async` function `sig`, whose Rust function is `id` and whose
    /// coroutines are `coroutine`, with `values`.
    pub(super) fn call_async(
        &mut self,
        sig: &Signature,
        coroutine: &Coroutine,
        id: &TokenStream,
        values: &[TokenStream],
    ) -> Typed {
        if let Some(awaiting) = &mut self.awaiting {
            awaiting.in_place = true;
            let passed = values.iter().zip(&sig.borrowed);
            let passed = passed.map(|(value, &borrowed)| pass(value, borrowed));
            let mut body = quote!(#id(yields, #(#passed),*));
            if self.boxes((sig.module, sig.name.clone())) {
                body = quote!(Box::pin(#body));
            }
            let code = if coroutine.resists_exit {
                quote!(yields.awaited(#body).await?)
            } else {
                quote!(#body.await.map_err(rt::Coroutine::raised)?)
            };
            return (code, sig.returns);
        }
        // The coroutine cannot borrow the functions that it takes.
        self.hold_functions(&mut sig.clone());
        let name = &coroutine.name;
        let ids: Vec<Ident> = (0..values.len())
            .map(|index| format_ident!("p{index}"))
            .collect();
        // The coroutine outlives the values that the arguments borrow.
        let kept = values.iter().zip(&sig.borrowed);
        let kept = kept.map(|(value, &borrowed)| {
            if borrowed {
                quote!((#value).clone())
            } else {
                value.clone()
            }
        });
        let passed = ids.iter().zip(&sig.borrowed);
        let passed = passed.map(|(id, &borrowed)| pass(&quote!(#id), borrowed));
        let result = expr::boxed((quote!(result), sig.returns));
        let code = quote!(({
            #(let #ids = #kept;)*
            rt::Coroutine::new(#name, move |yields| async move {
                let result = #id(&yields, #(#passed),*).await?;
                Ok(#result)
            })
        }));
        (code, RustType::Coroutine)
    }

    // Report whether the function being emitted must box the future of
    // `callee`. A future holds the ones it awaits, so a cycle of them would
    // have no size.
    fn boxes(&mut self, callee: FunctionKey) -> bool {
        // The gate rejects an `await` outside a function.
        let Some(function) = self.function.clone() else {
            return false;
        };
        let own = (self.module, function);
        let awaits = &self.shared.awaits;
        let mut seen = HashSet::new();
        let mut pending = vec![&callee];
        while let Some(function) = pending.pop() {
            if seen.insert(function) {
                let held = awaits.iter().filter(|&(_, &boxed)| !boxed);
                let held = held.filter(|((from, _), _)| from == function);
                pending.extend(held.map(|((_, to), _)| to));
            }
        }
        let cyclic = seen.contains(&own);
        let call = (own, callee);
        if let Some(&boxed) = awaits.get(&call) {
            return boxed;
        }
        Rc::make_mut(&mut self.shared.awaits).insert(call, cyclic);
        cyclic
    }

    /// Emit `send`, `throw` or `close` of the coroutine that `attr` reads the
    /// method of, or return `None` for a call of anything else.
    pub(super) fn drive(&mut self, call: &ExprCall) -> Result<Option<TokenStream>> {
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return Ok(None);
        };
        if !matches!(self.ty(attr.value.as_ref()), Ok(RustType::Coroutine)) {
            return Ok(None);
        }
        self.resumption(attr, &call.arguments.args, "coroutine")
            .map(Some)
    }
}

/// Reject a call of a method of a generator or a coroutine.
pub(super) fn unknown_method(node: &impl Ranged, name: &str, kind: &str) -> anyhow::Error {
    Unsupported::operation(node, format!("this call of method `{name}` of a {kind}"))
}

/// The argument that passes `value` to a parameter.
pub(super) fn pass(value: &TokenStream, borrowed: bool) -> TokenStream {
    if borrowed {
        quote!(&#value)
    } else {
        value.clone()
    }
}
