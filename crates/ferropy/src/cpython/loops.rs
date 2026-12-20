use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, StmtFor, StmtWhile};
use ruff_text_size::Ranged as _;

use super::function::Emitter;
use super::sites::{self, Candidate};
use super::values::Value;

impl Emitter<'_, '_> {
    pub(super) fn while_stmt(&mut self, stmt: &StmtWhile) -> Result<TokenStream> {
        let (exit, repeat) = self.enter_loop(stmt.range, &stmt.body);
        let back = self.labels.last().expect("the loop was entered").back;
        let test = self.condition(&stmt.test)?;
        let body = self.suite(&stmt.body);
        self.labels.pop();
        let body = body?;
        let back = back.on(&quote!(eval::back_edge(py)));
        let orelse = self.suite(&stmt.orelse)?;
        // `CPython` checks for signals where a loop jumps back.
        Ok(quote! {
            #exit: {
                #repeat: loop {
                    if !(#test) {
                        break #repeat;
                    }
                    #body
                    #back;
                }
                #orelse
            }
        })
    }

    pub(super) fn for_stmt(&mut self, stmt: &StmtFor) -> Result<TokenStream> {
        if stmt.is_async {
            return Err(Self::block(stmt.range, "an `async for` loop"));
        }
        if !matches!(*stmt.target, Expr::Name(_)) {
            return Err(Self::block(
                stmt.target.range(),
                "a loop target other than a name",
            ));
        }
        let (exit, repeat) = self.enter_loop(stmt.range, &stmt.body);
        let back = self.labels.last().expect("the loop was entered").back;
        let iterable = self.expr(&stmt.iter)?.into_object();
        // `GET_ITER` and `FOR_ITER` have the iterable's positions from 3.13,
        // and the statement's before.
        let (iter, whole) = (self.span(stmt.iter.range()), self.span(stmt.range));
        let candidates = |family| {
            vec![
                Candidate::At {
                    span: iter,
                    family,
                    nth: 0,
                },
                Candidate::At {
                    span: whole,
                    family,
                    nth: 0,
                },
            ]
        };
        let start = self.site_of(candidates(sites::ITER), stmt.iter.range());
        let next = self.site_of(candidates(sites::NEXT), stmt.iter.range());
        let item = self.fresh("item");
        let store = self.store(&stmt.target, Value::object(quote!(#item)))?;
        let body = self.suite(&stmt.body);
        self.labels.pop();
        let body = body?;
        let orelse = self.suite(&stmt.orelse)?;
        let start = start.on(&quote!((#iterable).try_iter()));
        let next = next.on(&quote!(item));
        let back = back.on(&quote!(eval::back_edge(py)));
        Ok(quote! {
            #exit: {
                let mut iterator = #start;
                #repeat: loop {
                    let #item = match iterator.next() {
                        Some(item) => #next,
                        None => break #repeat,
                    };
                    #store
                    #body
                    #back;
                }
                #orelse
            }
        })
    }
}
