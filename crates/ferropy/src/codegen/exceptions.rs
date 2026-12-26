use std::{collections::HashSet, mem};

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    ExceptHandler, ExceptHandlerExceptHandler, Expr, ExprName, StmtAssert, StmtRaise, StmtTry,
};
use ruff_text_size::Ranged;

use super::{Emitter, loops::Exits, unwind};
use crate::analysis::{
    self, deletions,
    exceptions::{self, Raised},
    flow::{self, clauses_before_finally},
};
use crate::rust_type::RustType;

// An exception that an `except` clause around the code caught.
#[derive(Clone)]
pub(super) struct Caught {
    // The variable that holds it.
    pub(super) id: Ident,
    // The name that the clause binds to it.
    name: Option<String>,
}

impl Emitter<'_, '_> {
    // Python makes the exception before its cause. Nothing can read the cause,
    // but making it can raise another exception.
    pub(super) fn raise(&mut self, raise: &StmtRaise) -> Result<()> {
        let exception = match (&raise.exc, self.caught.last()) {
            (Some(exception), _) => self.exception(exception)?,
            (None, Some(Caught { id, .. })) => quote!(#id.clone()),
            (None, None) => bail!("{}: no exception to raise", self.location(raise.start())),
        };
        let code = if let Some(cause) = exceptions::cause(raise) {
            let cause = self.exception(cause)?;
            quote!({
                let exception = #exception;
                let _ = #cause;
                return Err(exception);
            })
        } else {
            quote!(return Err(#exception);)
        };
        self.push(code);
        Ok(())
    }

    // Python evaluates the message only when the test fails.
    pub(super) fn assert(&mut self, assert: &StmtAssert) -> Result<()> {
        let before = self.bound.clone();
        let test = self.condition(&assert.test)?;
        self.bind_named(&before, &assert.test, Some(false));
        let fails = self.capture(|scope| {
            let message = match &assert.msg {
                Some(_) if analysis::passes(&scope.model, assert) => {
                    scope.push(quote!(unreachable!();));
                    return Ok(());
                }
                Some(message) => {
                    let message = scope.boxed(message)?;
                    quote!(Some(#message))
                }
                None => quote!(None),
            };
            scope.push(quote! {
                return Err(rt::Exception::raised(rt::ExceptionKind::AssertionError, #message));
            });
            Ok(())
        })?;
        self.bind_named(&before, &assert.test, Some(true));
        self.push(if flow::is_false(&assert.test) {
            fails
        } else {
            quote!(if !(#test) { #fails })
        });
        Ok(())
    }

    fn exception(&mut self, expr: &Expr) -> Result<TokenStream> {
        if let Expr::Name(name) = expr
            && let Some(exception) = self.caught(name)
        {
            return Ok(quote!(#exception.clone()));
        }
        let raised = Raised::of(&self.model, expr)
            .map_err(|error| anyhow!("{}: {}", self.location(expr.start()), error.message()))?;
        let class = format_ident!("{}", raised.class);
        let argument = if let Some(argument) = raised.argument {
            let value = self.boxed(argument)?;
            quote!(Some(#value))
        } else {
            quote!(None)
        };
        Ok(quote!(rt::Exception::raised(rt::ExceptionKind::#class, #argument)))
    }

    // The variable that holds the exception `name` reads, if an `except`
    // clause around the code bound it.
    pub(super) fn caught(&self, name: &ExprName) -> Option<Ident> {
        let caught = self
            .caught
            .iter()
            .rfind(|caught| caught.name.as_deref() == Some(name.id.as_str()))?;
        (self.bound.contains(name.id.as_str()) && exceptions::names_caught(&self.model, name))
            .then(|| caught.id.clone())
    }

    // Test whether an `except` clause for `classes` catches `exception`.
    pub(super) fn catches(&self, exception: &Ident, classes: &Expr) -> Result<TokenStream> {
        let kinds = exceptions::caught(&self.model, classes)
            .map(|class| match class {
                Ok(class) => Ok(format_ident!("{class}")),
                Err((class, error)) => Err(anyhow!(
                    "{}: {}",
                    self.location(class.start()),
                    error.message()
                )),
            })
            .collect::<Result<Vec<_>>>()?;
        if kinds.is_empty() {
            return Ok(quote!(false));
        }
        Ok(quote!((#(#exception.kind().is(rt::ExceptionKind::#kinds))||*)))
    }

    pub(super) fn try_statement(&mut self, clauses: &StmtTry) -> Result<()> {
        if clauses.is_star {
            bail!("{}: `except*` clause", self.location(clauses.start()));
        }
        if clauses.finalbody.is_empty() {
            self.handled(clauses)?;
        } else {
            self.finished(clauses)?;
        }
        if flow::clauses_diverge(&self.model, clauses)
            || flow::diverges(&self.model, &clauses.finalbody)
        {
            self.push(quote!(unreachable!();));
        }
        Ok(())
    }

    // Emit the clauses before `finally`. `unwind::route` turns an exception
    // in the `try` clause into the value of its block.
    fn handled(&mut self, clauses: &StmtTry) -> Result<()> {
        let number = self.tries;
        self.tries += 1;
        let before = self.bound.clone();
        let mut poisoned = self.poisoned.clone();
        let mut body = self.block(&clauses.body)?;
        // Any part of the `try` clause may have run before a handler does.
        let deleted = deletions::within(&clauses.body);
        let entry = before
            .iter()
            .filter(|name| !deleted.contains(name.as_str()))
            .cloned()
            .collect::<HashSet<_>>();
        poisoned.extend(self.poisoned.iter().cloned());
        let orelse = self.block(&clauses.orelse)?;
        let completes = !flow::diverges(&self.model, &clauses.body);
        let mut after = (completes && !flow::diverges(&self.model, &clauses.orelse))
            .then(|| self.bound.clone());
        let mut poisoned_after = self.poisoned.clone();

        let id = format_ident!("error{number}");
        let mut handlers = TokenStream::new();
        let mut exhaustive = false;
        let mut handled = false;
        for ExceptHandler::ExceptHandler(handler) in &clauses.handlers {
            self.bound.clone_from(&entry);
            self.poisoned.clone_from(&poisoned);
            let runs = flow::runs(&self.model, &handler.body);
            let body = if runs {
                self.handler(handler, &id)?
            } else {
                quote!(unreachable!();)
            };
            poisoned_after.extend(self.poisoned.drain());
            if runs && !flow::diverges(&self.model, &handler.body) {
                handled = true;
                after
                    .get_or_insert_with(|| self.bound.clone())
                    .retain(|name| self.bound.contains(name));
            }
            if let Some(classes) = &handler.type_ {
                let test = self.catches(&id, classes)?;
                handlers.extend(quote!(if #test { #body } else));
            } else {
                exhaustive = true;
                handlers.extend(quote!({ #body }));
            }
        }
        if !exhaustive {
            handlers.extend(quote!({ return Err(#id); }));
        }
        self.bound = after.unwrap_or(before);
        self.poisoned = poisoned_after;

        let attempt = unwind::try_label(number);
        let done = unwind::label("done", number);
        let otherwise = unwind::label("else", number);
        let next = if orelse.is_empty() { &done } else { &otherwise };
        if completes {
            body.extend(quote!(break #next;));
        }
        let caught = quote! {
            let #id: rt::Exception = #attempt: { #body };
            #handlers
        };
        self.push(if orelse.is_empty() {
            quote!(#done: { #caught })
        } else {
            let skip = handled.then(|| quote!(break #done;));
            quote!(#done: { #otherwise: { #caught #skip } #orelse })
        });
        Ok(())
    }

    fn handler(
        &mut self,
        handler: &ExceptHandlerExceptHandler,
        exception: &Ident,
    ) -> Result<TokenStream> {
        let name = handler.name.as_ref().map(ToString::to_string);
        self.capture(|scope| {
            if let Some(name) = &name {
                // Another module can read the name, which holds no value here.
                if scope.returns.is_none()
                    && scope
                        .shared
                        .globals
                        .contains_key(&(scope.module, name.clone()))
                {
                    let (path, _) = scope.global(scope.module, name, RustType::Value);
                    scope.push(quote!(
                        rt::Global::clear(&#path);
                        let _unbind = rt::Unbind(&#path);
                    ));
                }
                scope.bound.insert(name.clone());
                scope.poisoned.remove(name);
            }
            scope.caught.push(Caught {
                id: exception.clone(),
                name: name.clone(),
            });
            let body = scope.block(&handler.body);
            scope.caught.pop();
            scope.push(body?);
            if let Some(name) = &name {
                scope.bound.remove(name);
            }
            Ok(())
        })
    }

    // Emit a `finally` clause twice: for control that leaves the other
    // clauses early, which `unwind::route` turns into the value of their
    // block, and for control that reaches their end.
    fn finished(&mut self, clauses: &StmtTry) -> Result<()> {
        let number = self.tries;
        self.tries += 1;
        let before = self.bound.clone();
        let outside = self.exits.enter_finally(&before);
        let mut region = self.capture(|scope| {
            if clauses.handlers.is_empty() {
                let body = scope.block(&clauses.body)?;
                scope.push(body);
                Ok(())
            } else {
                scope.handled(clauses)
            }
        })?;
        let inside = self.exits.leave_finally(outside);
        let completes = !flow::clauses_diverge(&self.model, clauses);
        let after = mem::replace(&mut self.bound, before);
        let poisoned = self.poisoned.clone();
        for body in clauses_before_finally(clauses) {
            for name in deletions::within(body) {
                self.bound.remove(name);
            }
        }
        for ExceptHandler::ExceptHandler(handler) in &clauses.handlers {
            if let Some(name) = &handler.name {
                self.bound.remove(name.as_str());
            }
        }
        let early = self.block(&clauses.finalbody)?;
        self.exits.join(inside, &self.bound);

        let leave = unwind::finally_label(number);
        let next = unwind::label("next", number);
        let exit = format_ident!("exit{number}");
        let returns = self.returns.unwrap_or(RustType::None);
        let returned = self
            .returns
            .map(|_| quote!(rt::Exit::Return(value) => return Ok(value),));
        let Exits {
            next: again,
            after: end,
            ..
        } = &self.exits;
        let broken = (self.loop_depth > 0 && clauses_before_finally(clauses).any(flow::breaks))
            .then(|| quote!(rt::Exit::Break => break #end,));
        let continued = (self.loop_depth > 0
            && clauses_before_finally(clauses).any(flow::continues))
        .then(|| quote!(rt::Exit::Continue => continue #again,));
        let other = (returned.is_none() || broken.is_none() || continued.is_none())
            .then(|| quote!(_ => unreachable!(),));
        if completes {
            region.extend(quote!(break #next;));
        }
        let resume = (!flow::diverges(&self.model, &clauses.finalbody)).then(|| {
            quote! {
                match #exit {
                    rt::Exit::Raise(error) => return Err(error),
                    #returned
                    #broken
                    #continued
                    #other
                }
            }
        });
        self.push(quote! {
            #next: {
                let #exit: rt::Exit<#returns> = #leave: { #region };
                #early
                #resume
            }
        });
        if completes {
            // The first copy reported what this one rejects.
            let (rejected, silenced) = (self.rejected.len(), self.silenced.len());
            (self.bound, self.poisoned) = (after, poisoned);
            let normal = self.block(&clauses.finalbody)?;
            self.push(normal);
            self.rejected.truncate(rejected);
            self.silenced.truncate(silenced);
        }
        Ok(())
    }
}
