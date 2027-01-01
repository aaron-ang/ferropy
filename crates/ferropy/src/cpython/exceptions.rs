//! Emit `try` statements.
//!
//! Each block runs in a closure that returns a `PyResult<Flow>`, so that
//! `?` stops the block rather than the function. The statement then runs
//! the blocks in `CPython`'s order and carries out the `Flow` that ends it.
//! An exception is the handled one from the start of an `except` clause to
//! its end, and through a `finally` block that it entered, as in `CPython`.
//! Native code normalizes each exception that enters or leaves those
//! stretches, so it takes its `__context__` from the exception handled
//! where it was raised.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{
    ExceptHandler, ExceptHandlerExceptHandler, PythonVersion, Stmt, StmtTry, StmtWith, WithItem,
};
use ruff_text_size::Ranged as _;

use super::function::{Emitter, local_ident};
use super::sites;
use super::values::Value;
use crate::validation;

impl Emitter<'_, '_> {
    pub(super) fn try_stmt(&mut self, stmt: &StmtTry) -> Result<TokenStream> {
        if stmt.is_star && self.version() < PythonVersion::PY312 {
            // 3.11 exports no function that builds what the clauses raise.
            return Err(Self::block(stmt.range, "an `except*` clause"));
        }
        let body = self.closure(&stmt.body)?;
        let orelse = if stmt.orelse.is_empty() {
            quote!(Ok(Flow::Next))
        } else {
            self.closure(&stmt.orelse)?
        };
        let caught = if stmt.handlers.is_empty() {
            quote!(Err(err))
        } else {
            let mut clauses = TokenStream::new();
            for handler in &stmt.handlers {
                clauses.extend(if stmt.is_star {
                    self.star_clause(handler)?
                } else {
                    self.clause(handler)?
                });
            }
            if stmt.is_star {
                quote! {
                    ferropy_cpython::groups::handle(&frame, err, |groups| {
                        #clauses
                        Ok(())
                    })
                    .map(|()| Flow::Next)
                }
            } else {
                // An exception that no clause matches propagates unchanged.
                quote! {{
                    let err = errors::normalize(py, err);
                    errors::handling(py, &err, || {
                        (|| -> PyResult<Flow<'py>> {
                            #clauses
                            Err(err.clone_ref(py))
                        })()
                        .map_err(|err| errors::normalize(py, err))
                    })
                }}
            }
        };
        let pending = quote! {
            match #body {
                Ok(Flow::Next) => #orelse,
                Ok(flow) => Ok(flow),
                Err(err) => #caught,
            }
        };
        let flow = if stmt.finalbody.is_empty() {
            quote!((#pending)?)
        } else {
            let finally = self.handler(&stmt.finalbody)?;
            let mut save = self.save();
            let mut release = TokenStream::new();
            if !save.is_empty() {
                save = quote!(if pending.is_err() { #save });
                release = quote!(frame.release(););
            }
            // A `finally` block that ends with `return`, `break` or
            // `continue` replaces how the statement ends, even by raising.
            quote! {{
                let pending: PyResult<Flow<'py>> = #pending;
                #save
                let mut finally = #finally;
                match pending {
                    Ok(flow) => match finally()? {
                        Flow::Next => flow,
                        other => other,
                    },
                    Err(err) => {
                        let err = errors::normalize(py, err);
                        let ended = errors::handling(py, &err, || {
                            finally().map_err(|err| errors::normalize(py, err))
                        })?;
                        match ended {
                            Flow::Next => return Err(err),
                            other => {
                                #release
                                other
                            }
                        }
                    }
                }
            }}
        };
        let dispatch = self.dispatch();
        Ok(quote! {
            match #flow {
                Flow::Next => {}
                #dispatch
            }
        })
    }

    pub(super) fn with_stmt(&mut self, stmt: &StmtWith) -> Result<TokenStream> {
        if stmt.is_async {
            return Err(Self::block(stmt.range, "an `async with` statement"));
        }
        self.with_items(&stmt.items, &stmt.body)
    }

    fn with_items(&mut self, items: &[WithItem], body: &[Stmt]) -> Result<TokenStream> {
        let Some((item, rest)) = items.split_first() else {
            return self.suite(body);
        };
        let manager = self.expr(&item.context_expr)?.into_object();
        let enter_site = self.site(item.context_expr.range(), sites::ENTER);
        let enter = enter_site.on(&quote!(object::enter(&(#manager))));
        let exit_normal_site = self.site(item.context_expr.range(), sites::EXIT_NORMAL);
        let exit_normal = exit_normal_site.on(&quote!(object::exit_normal(&exit)));
        let exit_error_site = self.site(item.context_expr.range(), sites::EXIT_ERROR);
        let exit_error = exit_error_site.on(&quote!(object::exit_error(&exit, &err)));

        self.depth += 1;
        let store = if let Some(target) = &item.optional_vars {
            self.store(target, Value::object(quote!(entered)))?
        } else {
            quote!(let _ = entered;)
        };
        let inner = self.with_items(rest, body)?;
        self.depth -= 1;

        let mut save = self.save();
        let mut release = TokenStream::new();
        if !save.is_empty() {
            save = quote!(if pending.is_err() { #save });
            release = quote!(frame.release(););
        }
        let dispatch = self.dispatch();
        Ok(quote! {{
            let (exit, entered) = #enter;
            let pending: PyResult<Flow<'py>> = (|| -> PyResult<Flow<'py>> {
                #store
                #inner
                #[allow(unreachable_code)]
                Ok(Flow::Next)
            })();
            #save
            let flow = match pending {
                Ok(flow) => {
                    #exit_normal;
                    flow
                }
                Err(err) => {
                    let err = errors::normalize(py, err);
                    let suppressed = errors::handling(py, &err, || {
                        (|| -> PyResult<bool> { Ok(#exit_error) })()
                            .map_err(|err| errors::normalize(py, err))
                    })?;
                    if suppressed {
                        #release
                        Flow::Next
                    } else {
                        return Err(err);
                    }
                }
            };
            match flow {
                Flow::Next => {}
                #dispatch
            }
        }})
    }

    /// The `except` clause `handler`, which returns how the clause ended
    /// from the closure that handles the exception if it matches.
    fn clause(&mut self, handler: &ExceptHandler) -> Result<TokenStream> {
        let ExceptHandler::ExceptHandler(handler) = handler;
        let matched = if let Some(class) = &handler.type_ {
            let class = self.expr(class)?.into_object();
            let site = self.site(handler.range, sites::MATCH);
            site.on(&quote!(errors::matches(py, &err, &(#class))))
        } else {
            quote!(true)
        };
        let run = self.run(handler, quote!(err.value(py).clone().into_any()))?;
        Ok(quote! {
            if #matched {
                #run
                return result;
            }
        })
    }

    /// The `except*` clause `handler`, which runs for the part of the
    /// exception that it matches. What it raises waits until every clause
    /// has run.
    fn star_clause(&mut self, handler: &ExceptHandler) -> Result<TokenStream> {
        let ExceptHandler::ExceptHandler(handler) = handler;
        // CPython raises `SyntaxError` for one.
        if let Some(&(range, keyword)) = validation::leaving_jumps(&handler.body).first() {
            let construct = format!("`{keyword}` in an `except*` clause");
            return Err(Self::block(range, &construct));
        }
        let class = handler
            .type_
            .as_ref()
            .expect("the parser requires the class of an `except*` clause");
        let class = self.expr(class)?.into_object();
        let site = self.site(handler.range, sites::MATCH).index();
        let run = self.run(handler, quote!(group.clone()))?;
        Ok(quote! {
            if let Some(group) = groups.take(&frame, &(#class), #site)? {
                #run
                if let Err(err) = result {
                    groups.raised(py, err)?;
                }
            }
        })
    }

    // Statements that run the clause's body while its name holds `exc`, and
    // leave how the body ended in `result`.
    fn run(
        &mut self,
        handler: &ExceptHandlerExceptHandler,
        exc: TokenStream,
    ) -> Result<TokenStream> {
        let body = self.handler(&handler.body)?;
        // `except E as name` binds the exception and unbinds the name when
        // the clause ends, however it ends.
        let (bind, unbind) = match &handler.name {
            Some(name) => {
                let target = name.as_str();
                let bind = self.bind(target, Value::object(exc));
                let local = local_ident(target);
                (bind, quote!(#local = None;))
            }
            None => (TokenStream::new(), TokenStream::new()),
        };
        // The clause may look at the exception's traceback.
        let save = self.save();
        let release = if save.is_empty() {
            TokenStream::new()
        } else {
            quote!(frame.release();)
        };
        Ok(quote! {
            #bind
            #save
            let result = (#body)();
            #unbind
            #release
        })
    }

    fn closure(&mut self, suite: &[Stmt]) -> Result<TokenStream> {
        let function = self.function(suite)?;
        Ok(quote!((#function)()))
    }

    // The closure of a block that handles an exception.
    fn handler(&mut self, suite: &[Stmt]) -> Result<TokenStream> {
        self.handling += 1;
        let function = self.function(suite);
        self.handling -= 1;
        function
    }

    fn function(&mut self, suite: &[Stmt]) -> Result<TokenStream> {
        self.depth += 1;
        let code = self.suite(suite);
        self.depth -= 1;
        let code = code?;
        Ok(quote! {
            || -> PyResult<Flow<'py>> {
                #code
                #[allow(unreachable_code)]
                Ok(Flow::Next)
            }
        })
    }

    fn dispatch(&self) -> TokenStream {
        let mut arms = TokenStream::new();
        for label in self.labels.iter().filter(|label| label.depth == self.depth) {
            let (exit, repeat, id) = (&label.exit, &label.repeat, label.id);
            // A `continue` in a block jumps back once the block has run its
            // `finally` clauses; the check takes the loop's own jump's
            // place, as the release may place the `continue`'s anywhere.
            let back = label.back.on(&quote!(eval::back_edge(py)));
            arms.extend(quote! {
                Flow::Break(#id) => break #exit,
                Flow::Continue(#id) => {
                    #back;
                    continue #repeat;
                }
            });
        }
        if self.depth > 0 {
            // A closure passes on what it cannot carry out itself.
            quote! {
                #arms
                flow => return Ok(flow),
            }
        } else {
            quote! {
                Flow::Return(value) => return Ok(value),
                #arms
                Flow::Break(_) | Flow::Continue(_) => {
                    unreachable!("every loop outside a closure has an arm")
                }
            }
        }
    }
}
