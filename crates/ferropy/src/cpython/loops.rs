use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, StmtFor, StmtWhile};
use ruff_text_size::Ranged as _;
use ty_python_semantic::{HasType as _, types::KnownClass};

use super::function::Emitter;
use super::sites::{self, Candidate, Check};
use super::values::{Repr, Shape, Value};
use crate::{analysis, rust_type};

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
        let iterable = self.iterable(&stmt.iter)?;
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
        let (start, repr) = match iterable {
            Iterable::Range {
                callee,
                bounds,
                call,
            } => {
                let names: Vec<_> = bounds.iter().map(|_| self.fresh("x")).collect();
                let args = call.on(&quote!(PyTuple::new(py, [#(#names.into_object(py)),*])));
                let range = call.on(&quote!(f.call1(#args)));
                let iterator = start.on(&quote!(range.try_iter()));
                let start = quote!({
                    let f = #callee;
                    #(let #names = #bounds;)*
                    match iter::Range::count(&f, &[#(&#names),*]) {
                        Some(range) => range,
                        None => {
                            let range = #range;
                            iter::Range::iterate(#iterator)
                        }
                    }
                });
                (start, Repr::Int)
            }
            Iterable::List(iterable) => (start.on(&quote!(iter::Items::new(#iterable))), Repr::Obj),
            Iterable::Object(iterable) => (start.on(&quote!((#iterable).try_iter())), Repr::Obj),
        };
        let item = self.fresh("item");
        let store = self.store(&stmt.target, Value::new(quote!(#item), repr))?;
        let body = self.suite(&stmt.body);
        self.labels.pop();
        let body = body?;
        let orelse = self.suite(&stmt.orelse)?;
        // `CPython` lets go of the iterator once it runs out, before `else`.
        let release = (!stmt.orelse.is_empty()).then(|| quote!(drop(iterator);));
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
                #release
                #orelse
            }
        })
    }

    /// Emit a loop's iterable, which is evaluated once before the loop.
    fn iterable(&mut self, iterable: &Expr) -> Result<Iterable> {
        if let Expr::Call(call) = iterable
            && analysis::builtin(self.model, &call.func, "range")
            && call.arguments.keywords.is_empty()
            && (1..=3).contains(&call.arguments.args.len())
            && call
                .arguments
                .args
                .iter()
                .all(|arg| !arg.is_starred_expr() && matches!(self.shape(arg), Ok(Shape::Int)))
        {
            let callee = self.name("range", call.func.range()).into_object();
            let bounds = call
                .arguments
                .args
                .iter()
                .map(|arg| Ok(self.expr(arg)?.into_repr(Repr::Int)))
                .collect::<Result<_>>()?;
            let call = self.site(call.range(), sites::CALL);
            return Ok(Iterable::Range {
                callee,
                bounds,
                call,
            });
        }
        let list = self.is_list(iterable);
        let object = self.expr(iterable)?.into_object();
        Ok(if list {
            Iterable::List(object)
        } else {
            Iterable::Object(object)
        })
    }

    /// Whether ty proves that `expr` is a `list`, which includes instances
    /// of its subclasses.
    fn is_list(&self, expr: &Expr) -> bool {
        let db = self.model.db();
        let environment = self.model.program_environment();
        expr.inferred_type(self.model).is_some_and(|ty| {
            !rust_type::contains_dynamic(db, ty)
                && ty.is_assignable_to(
                    db,
                    &environment,
                    KnownClass::List.to_instance(db, &environment),
                )
        })
    }
}

/// A loop's iterable, as the loop steps through it.
enum Iterable {
    /// `range(...)` with the builtin `range` and bounds that ty proves are
    /// `int`s, held as `Int`s, which the loop counts natively when it can.
    Range {
        callee: TokenStream,
        bounds: Vec<TokenStream>,
        call: Check,
    },
    /// An iterable that ty proves is a `list`, as an object.
    List(TokenStream),
    /// Any other iterable, as an object.
    Object(TokenStream),
}
