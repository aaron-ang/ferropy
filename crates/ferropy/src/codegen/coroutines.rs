//! Emit the calls of `async` functions.

use std::collections::HashSet;

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprAwait, ExprCall, PythonVersion};
use ruff_text_size::Ranged;

use super::{
    Emitter, Signature, Unsupported,
    expr::{self, Typed},
    projection::Consumption,
    state::FunctionKey,
};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    /// Run the body of the function that `expr` calls as part of the one that
    /// awaits it.
    pub(super) fn awaited(
        &mut self,
        expr: &ExprAwait,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let Expr::Call(call) = expr.value.as_ref() else {
            bail!("{}: await of a value", self.location(expr.start()));
        };
        self.called(call, inferred, consumption, true)
    }

    /// Call the `async` function `sig`, whose Rust function is `id` and whose
    /// coroutines are named `name`, with `values`.
    pub(super) fn call_async(
        &mut self,
        sig: &Signature,
        name: &str,
        id: &TokenStream,
        values: &[TokenStream],
    ) -> Typed {
        if self.awaiting {
            let passed = values.iter().zip(&sig.borrowed);
            let passed = passed.map(|(value, &borrowed)| pass(value, borrowed));
            let mut body = quote!(#id(yields, #(#passed),*));
            if self.boxes((sig.module, sig.name.clone())) {
                body = quote!(Box::pin(#body));
            }
            let code = quote!(#body.await.map_err(rt::Coroutine::raised)?);
            return (code, sig.returns);
        }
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
        let function = self.function.clone().expect("only functions await");
        let own = (self.module, function);
        let awaits = &mut self.shared.awaits;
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
        *awaits.entry((own, callee)).or_insert(cyclic)
    }

    /// Emit a statement that calls a method of the coroutine that `attr` makes,
    /// or return `None` for a call of anything else.
    pub(super) fn drive(&mut self, call: &ExprCall) -> Result<Option<TokenStream>> {
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return Ok(None);
        };
        if !self
            .ty(attr.value.as_ref())
            .is_ok_and(|ty| ty == RustType::Coroutine)
        {
            return Ok(None);
        }
        let (coroutine, _) = self.expr(&attr.value)?;
        let args = call.arguments.args.as_ref();
        Ok(Some(match (attr.attr.as_str(), args) {
            ("send", [value]) => {
                let value = self.boxed(value)?;
                quote!(#coroutine.send(#value)?;)
            }
            ("throw", [exception]) => {
                let exception = self.thrown(exception)?;
                // The coroutine has not started, so the exception leaves it at
                // once. Python 3.12 stopped replacing a `StopIteration` there.
                let replaced = (self.python() < PythonVersion::PY312)
                    .then(|| quote!(.map_err(rt::Coroutine::raised)));
                quote!(#coroutine.throw(#exception) #replaced ?;)
            }
            ("close", []) => quote!(#coroutine.close()?;),
            _ => return Err(unknown_method(attr, "coroutine")),
        }))
    }
}

/// Reject a call of a method of a generator or a coroutine.
pub(super) fn unknown_method(attr: &ExprAttribute, kind: &str) -> anyhow::Error {
    Unsupported::operation(
        attr,
        format!("this call of method `{}` of a {kind}", attr.attr),
    )
}

/// The argument that passes `value` to a parameter.
pub(super) fn pass(value: &TokenStream, borrowed: bool) -> TokenStream {
    if borrowed {
        quote!(&#value)
    } else {
        value.clone()
    }
}
