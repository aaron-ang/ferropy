//! Emit the calls of `async` functions.

use std::{collections::HashSet, mem, rc::Rc};

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Emitter, Signature, Unsupported,
    expr::{self, Typed},
    operands::Operand,
    projection::Consumption,
    state::{Awaiting, Coroutine, FunctionKey},
};
use ferropy_hir::ops::HirPythonVersion;
use ferropy_hir::query::{AsyncKind as Kind, TypedNode};
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::Spanned;

// What an `await` gives.
enum Awaited {
    // The result of a body that ran in place.
    Result(Typed),
    // The tagged result of a coroutine or an object.
    Value(TokenStream),
}

impl Emitter<'_> {
    /// Run the body of the function that `operand` calls as part of the one that
    /// awaits it, or await the value that the operand gives.
    pub(super) fn awaited(
        &mut self,
        node: impl Into<TypedNode> + Copy,
        operand: &Operand,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let value = match self.awaited_operand(operand, inferred, consumption)? {
            Awaited::Result(result) => return Ok(result),
            Awaited::Value(value) => value,
        };
        self.resumed(value, node, inferred)
    }

    /// Await `operand` in a statement, which drops the result unchecked.
    pub(super) fn await_statement(
        &mut self,
        operand: &Operand,
        inferred: RustType,
    ) -> Result<TokenStream> {
        let operand = self.awaited_operand(operand, inferred, Consumption::Typed)?;
        let (Awaited::Result((code, _)) | Awaited::Value(code)) = operand;
        Ok(quote!(#code;))
    }

    fn awaited_operand(
        &mut self,
        operand: &Operand,
        result: RustType,
        consumption: Consumption,
    ) -> Result<Awaited> {
        if let Some(value) = self.async_operation(operand)? {
            return Ok(Awaited::Value(value));
        }
        if let Some(value) = self.asyncio_awaited_operand(operand, result)? {
            return Ok(Awaited::Value(value));
        }
        let ty = self.operand_type(operand)?;
        let (value, ty) = if ty == RustType::Coroutine && operand.is_call() {
            let awaiting = Awaiting {
                result,
                in_place: false,
            };
            let outer = self.awaiting.replace(awaiting);
            let called = self.emit_call_operand(operand, ty, consumption);
            let awaiting = mem::replace(&mut self.awaiting, outer);
            let called = called?;
            if awaiting.is_some_and(|awaiting| awaiting.in_place) {
                return Ok(Awaited::Result(called));
            }
            called
        } else if matches!(ty, RustType::Object(_) | RustType::Union(_)) {
            let items = self.awaitable(operand)?;
            let value = quote!(({ let items = #items; yields.all(items).await? }));
            return Ok(Awaited::Value(value));
        } else {
            self.value_operand(operand)?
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
    fn async_operation(&mut self, operand: &Operand) -> Result<Option<TokenStream>> {
        let Some((call_range, has_keywords, kind, iterator, arguments)) =
            self.async_operation_operand(operand)
        else {
            return Ok(None);
        };
        if has_keywords {
            return Err(Unsupported::operation(
                &call_range,
                "a call with keyword arguments",
            ));
        }
        let iterator = self.boxed_operand(&iterator)?;
        Ok(Some(match (kind, arguments.as_slice()) {
            (Kind::Next, []) => {
                quote!(({ let iterator = #iterator; yields.anext(iterator).await? }))
            }
            (Kind::Next, [default]) => {
                let default = self.boxed_operand(default)?;
                quote!(({
                    let iterator = #iterator;
                    let default = #default;
                    yields.anext_or(iterator, default).await?
                }))
            }
            (Kind::Send, [value]) => {
                let value = self.boxed_operand(value)?;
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
                return Err(Unsupported::operation(&call_range, construct));
            }
        }))
    }

    /// Emit `aiter` of `iterable`, whose result has the type `inferred`.
    pub(super) fn aiter(&mut self, iterable: &Operand, inferred: RustType) -> Result<Typed> {
        let iterable = self.boxed_operand(iterable)?;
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
    fn awaitable(&mut self, operand: &Operand) -> Result<TokenStream> {
        let object = self.borrowed_operand(operand)?;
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

    /// Emit `send`, `throw` or `close` of the coroutine that `callee` reads the
    /// method of, or return `None` for a call of anything else.
    pub(super) fn drive(
        &mut self,
        callee: &Operand,
        args: &[Operand],
    ) -> Result<Option<TokenStream>> {
        let Some((attr_range, receiver, name)) = self.coroutine_method_target(callee) else {
            return Ok(None);
        };
        self.resumption(&attr_range, &receiver, name, args, "coroutine")
            .map(Some)
    }
}

/// Reject a call of a method of a generator or a coroutine.
pub(super) fn unknown_method(node: &impl Spanned, name: &str, kind: &str) -> anyhow::Error {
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
