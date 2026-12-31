//! Emit the calls of `asyncio` and of the methods of its futures.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprAttribute, ExprCall};
use ruff_text_size::Ranged;

use super::{
    Emitter, Unsupported, coroutines,
    expr::{self, Typed},
};
use crate::{analysis::aliases::InferredType, library::Operation, rust_type::RustType};

impl Emitter<'_, '_> {
    /// Emit a call of the function `operation` whose result no `await` takes at
    /// once.
    pub(super) fn asyncio_call(
        &mut self,
        call: &ExprCall,
        operation: Operation,
        inferred: RustType,
    ) -> Result<Typed> {
        Ok(match operation {
            Operation::Run => {
                let coroutine = self.scheduled(call, "asyncio.run")?;
                let result = quote!(rt::asyncio::run(#coroutine)?);
                self.resumed(result, call.inferred_type(&self.model), inferred)?
            }
            Operation::CreateTask => {
                let coroutine = self.scheduled(call, "asyncio.create_task")?;
                let task = quote!(rt::asyncio::create_task(#coroutine)?);
                (task, RustType::Future)
            }
            Operation::Gather => (self.gathered(call)?, RustType::Future),
            Operation::Sleep => {
                let (setup, delay, result) = self.sleep(call)?;
                let code = quote!(({ #setup rt::asyncio::sleep(#delay, #result, PYTHON) }));
                (code, RustType::Coroutine)
            }
        })
    }

    // The coroutine that is the only argument of `call`, a call of `name`.
    fn scheduled(&mut self, call: &ExprCall, name: &str) -> Result<TokenStream> {
        self.check_no_keywords(call)?;
        let [coroutine] = &*call.arguments.args else {
            bail!("{}: `{name}` arguments", self.location(call.start()));
        };
        let (value, ty) = self.expr(coroutine)?;
        if ty != RustType::Coroutine {
            let construct = format!("`{name}` with a value other than a coroutine");
            return Err(Unsupported::planned(coroutine, construct));
        }
        Ok(value)
    }

    // The future of `call`, a call of `asyncio.gather`.
    fn gathered(&mut self, call: &ExprCall) -> Result<TokenStream> {
        let awaitables = self.elements(&call.arguments.args)?;
        let returns = match &*call.arguments.keywords {
            [] => quote!(false),
            [keyword] if keyword.arg.as_deref() == Some("return_exceptions") => {
                self.expected(&keyword.value, RustType::Bool)?
            }
            _ => bail!("{}: keyword arguments", self.location(call.start())),
        };
        Ok(quote!(({
            let awaitables = #awaitables;
            let returns = #returns;
            rt::asyncio::gather(awaitables, returns, PYTHON)?
        })))
    }

    // The statements that evaluate the arguments of `asyncio.sleep`, and the
    // delay and the result.
    fn sleep(&mut self, call: &ExprCall) -> Result<(TokenStream, TokenStream, TokenStream)> {
        let (delay, result) = match (&*call.arguments.args, &*call.arguments.keywords) {
            ([delay], []) => (delay, None),
            ([delay, result], []) => (delay, Some(result)),
            ([delay], [keyword]) if keyword.arg.as_deref() == Some("result") => {
                (delay, Some(&keyword.value))
            }
            _ => bail!("{}: `sleep` arguments", self.location(call.start())),
        };
        let delay = self.boxed(delay)?;
        let result = if let Some(result) = result {
            self.boxed(result)?
        } else {
            quote!(Value::None)
        };
        let setup = quote! {
            let delay = #delay;
            let result = #result;
        };
        Ok((setup, quote!(delay), quote!(result)))
    }

    /// Await `call` in place if it calls `asyncio.sleep`, or `asyncio.gather`
    /// whose `result` ty gives as a tuple though it is a list, and give the
    /// tagged result.
    pub(super) fn asyncio_awaited(
        &mut self,
        call: &ExprCall,
        result: RustType,
    ) -> Result<Option<TokenStream>> {
        let function = self.program.library_function(self.module, &call.func);
        let Some(operation) = function.and_then(|function| function.operation) else {
            return Ok(None);
        };
        let guard = self.library_guard(&call.func)?;
        Ok(match operation {
            Operation::Sleep => {
                let (setup, delay, result) = self.sleep(call)?;
                Some(quote!(({ #guard #setup yields.sleep(#delay, #result, PYTHON).await? })))
            }
            Operation::Gather if result == RustType::Tuple => {
                let future = self.gathered(call)?;
                Some(quote!(({
                    #guard
                    let future = #future;
                    Value::from(rt::asyncio::unpacked(yields.future(future).await?)?)
                })))
            }
            _ => None,
        })
    }

    /// Emit a call of the method of a future that `attr` reads.
    pub(super) fn future_method(
        &mut self,
        call: &ExprCall,
        attr: &ExprAttribute,
        inferred: RustType,
    ) -> Result<Typed> {
        let (future, _) = self.borrowed(&attr.value)?;
        let arguments = &call.arguments;
        let message = match (&*arguments.args, &*arguments.keywords) {
            ([], []) => None,
            ([message], []) if !message.is_starred_expr() => Some(message),
            ([], [keyword]) if keyword.arg.as_deref() == Some("msg") => Some(&keyword.value),
            _ => return Err(coroutines::unknown_method(attr, "future")),
        };
        Ok(match (attr.attr.as_str(), message) {
            ("cancel", None) => (quote!(#future.cancel(None)?), RustType::Bool),
            ("cancel", Some(message)) => {
                let message: &Expr = message;
                let message = self.expr(message)?;
                let message = expr::boxed(message);
                let code = quote!(#future.cancel(#message.optional(Ok)?.as_ref())?);
                (code, RustType::Bool)
            }
            ("cancelled", None) => (quote!(#future.is_cancelled()), RustType::Bool),
            ("done", None) => (quote!(#future.is_done()), RustType::Bool),
            ("result", None) => {
                let result = quote!(#future.result()?);
                self.resumed(result, call.inferred_type(&self.model), inferred)?
            }
            ("exception", None) => (quote!(#future.exception()?), RustType::Exception.optional()),
            _ => return Err(coroutines::unknown_method(attr, "future")),
        })
    }
}
