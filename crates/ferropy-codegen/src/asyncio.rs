//! Emit the calls of `asyncio` and of the methods of its futures.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;

use super::{
    Emitter, Unsupported,
    arguments::KeywordArg,
    coroutines,
    expr::{self, Typed},
    operands::Operand,
};
use ferropy_hir::library::Operation;
use ferropy_hir::query::TypedNode;
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::Spanned;

impl Emitter<'_> {
    /// Emit a call of the function `operation` whose result no `await` takes at
    /// once.
    pub(super) fn asyncio_call(
        &mut self,
        node: &(impl Spanned + Into<TypedNode> + Copy),
        args: &[Operand],
        keywords: &[KeywordArg<'_>],
        operation: Operation,
        inferred: RustType,
    ) -> Result<Typed> {
        Ok(match operation {
            Operation::Run => {
                let coroutine = self.scheduled(node, args, keywords, "asyncio.run")?;
                let result = quote!(rt::asyncio::run(#coroutine)?);
                self.resumed(result, *node, inferred)?
            }
            Operation::CreateTask => {
                let coroutine = self.scheduled(node, args, keywords, "asyncio.create_task")?;
                let task = quote!(rt::asyncio::create_task(#coroutine)?);
                (task, RustType::Future)
            }
            Operation::Gather => (self.gathered(node, args, keywords)?, RustType::Future),
            Operation::Sleep => {
                let (setup, delay, result) = self.sleep(node, args, keywords)?;
                let code = quote!(({ #setup rt::asyncio::sleep(#delay, #result, PYTHON) }));
                (code, RustType::Coroutine)
            }
        })
    }

    // The coroutine that is the only argument of a call of `name`.
    fn scheduled(
        &mut self,
        node: &impl Spanned,
        args: &[Operand],
        keywords: &[KeywordArg<'_>],
        name: &str,
    ) -> Result<TokenStream> {
        if !keywords.is_empty() {
            return Err(Unsupported::operation(
                node,
                "a call with keyword arguments",
            ));
        }
        let [coroutine] = args else {
            bail!("{}: `{name}` arguments", self.location(node.start()));
        };
        let (value, ty) = self.value_operand(coroutine)?;
        if ty != RustType::Coroutine {
            let construct = format!("`{name}` with a value other than a coroutine");
            return Err(Unsupported::planned(&coroutine.range(), construct));
        }
        Ok(value)
    }

    // The future of a call of `asyncio.gather`.
    fn gathered(
        &mut self,
        node: &impl Spanned,
        args: &[Operand],
        keywords: &[KeywordArg<'_>],
    ) -> Result<TokenStream> {
        let awaitables = self.operand_elements(args)?;
        let returns = match keywords {
            [] => quote!(false),
            [keyword] if keyword.name == Some("return_exceptions") => {
                self.expected_operand(&keyword.value, RustType::Bool)?
            }
            _ => bail!("{}: keyword arguments", self.location(node.start())),
        };
        Ok(quote!(({
            let awaitables = #awaitables;
            let returns = #returns;
            rt::asyncio::gather(awaitables, returns, PYTHON)?
        })))
    }

    // The statements that evaluate the arguments of `asyncio.sleep`, and the
    // delay and the result.
    fn sleep(
        &mut self,
        node: &impl Spanned,
        args: &[Operand],
        keywords: &[KeywordArg<'_>],
    ) -> Result<(TokenStream, TokenStream, TokenStream)> {
        let (delay, result) = match (args, keywords) {
            ([delay], []) => (delay, None),
            ([delay, result], []) => (delay, Some(result)),
            ([delay], [keyword]) if keyword.name == Some("result") => (delay, Some(&keyword.value)),
            _ => bail!("{}: `sleep` arguments", self.location(node.start())),
        };
        let delay = self.boxed_operand(delay)?;
        let result = if let Some(result) = result {
            self.boxed_operand(result)?
        } else {
            quote!(Value::None)
        };
        let setup = quote! {
            let delay = #delay;
            let result = #result;
        };
        Ok((setup, quote!(delay), quote!(result)))
    }

    /// Await a call in place if it calls `asyncio.sleep`, or `asyncio.gather`
    /// whose `result` ty gives as a tuple though it is a list, and give the
    /// tagged result.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn asyncio_awaited(
        &mut self,
        node: &impl Spanned,
        operation: Operation,
        guard: Option<&TokenStream>,
        args: &[Operand],
        keywords: &[KeywordArg<'_>],
        result: RustType,
    ) -> Result<Option<TokenStream>> {
        Ok(match operation {
            Operation::Sleep => {
                let (setup, delay, result) = self.sleep(node, args, keywords)?;
                Some(quote!(({ #guard #setup yields.sleep(#delay, #result, PYTHON).await? })))
            }
            Operation::Gather if result == RustType::Tuple => {
                let future = self.gathered(node, args, keywords)?;
                Some(quote!(({
                    #guard
                    let future = #future;
                    Value::from(rt::asyncio::unpacked(yields.future(future).await?)?)
                })))
            }
            _ => None,
        })
    }

    /// Emit a call of the method of a future.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn future_method(
        &mut self,
        call_node: &(impl Spanned + Into<TypedNode> + Copy),
        attr_node: &impl Spanned,
        receiver: &Operand,
        name: &str,
        args: &[Operand],
        keywords: &[KeywordArg<'_>],
        inferred: RustType,
    ) -> Result<Typed> {
        let (future, _) = self.borrowed_operand(receiver)?;
        let message = match (args, keywords) {
            ([], []) => None,
            ([message], []) if !message.is_starred() => Some(message),
            ([], [keyword]) if keyword.name == Some("msg") => Some(&keyword.value),
            _ => return Err(coroutines::unknown_method(attr_node, name, "future")),
        };
        Ok(match (name, message) {
            ("cancel", None) => (quote!(#future.cancel(None)?), RustType::Bool),
            ("cancel", Some(message)) => {
                let message = self.value_operand(message)?;
                let message = expr::boxed(message);
                let code = quote!(#future.cancel(#message.optional(Ok)?.as_ref())?);
                (code, RustType::Bool)
            }
            ("cancelled", None) => (quote!(#future.is_cancelled()), RustType::Bool),
            ("done", None) => (quote!(#future.is_done()), RustType::Bool),
            ("result", None) => {
                let result = quote!(#future.result()?);
                self.resumed(result, *call_node, inferred)?
            }
            ("exception", None) => (quote!(#future.exception()?), RustType::Exception.optional()),
            _ => return Err(coroutines::unknown_method(attr_node, name, "future")),
        })
    }
}
