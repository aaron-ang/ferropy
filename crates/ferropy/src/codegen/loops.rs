use std::{collections::HashSet, mem};

use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::quote;
use ruff_python_ast::{Expr, ExprCall, ExprList, ExprTuple, Stmt, StmtFor, StmtWhile};
use ruff_text_size::Ranged;
use syn::Lifetime;

use super::sequence::Sequence;
use super::{
    Emitter, Unsupported, expr,
    iteration::{Iterated, Kind, Pass},
    stmt::Source,
    unwind,
};
use crate::analysis::{self, deletions, dunder::Dunder, flow, ownership::Operations};
use crate::hir::{
    body::{BlockId, HirBody, StmtId},
    resolve::builtins,
};
use crate::rust_type::RustType::{self, Int, List};

// How an `async for` or async comprehension awaits its next item.
enum Awaited {
    Generator(TokenStream),
    Custom { number: usize, item: TokenStream },
}

// The head of a loop whose iterable is evaluated, ready to bind its target.
pub(super) struct Head<'a> {
    pass: Pass,
    target: &'a Expr,
    // The code that awaits the next item of `items`, in an `async` pass.
    awaited: Option<Awaited>,
}

// Where the exits of a loop go, and the names bound there.
#[derive(Clone, Default)]
pub(super) struct Exits {
    // The label of a block around the loop and its `else` clause, which
    // `break` leaves when the innermost Rust loop is not all it leaves.
    block: Option<Lifetime>,
    // The label of the innermost Rust loop. An exit in the `else` clause of
    // a nested loop needs it, since it leaves that loop's block.
    pub(super) next: Option<Lifetime>,
    // The label that `break` names, if any.
    pub(super) after: Option<Lifetime>,
    // The names bound at every `break` so far.
    bound: Option<HashSet<String>>,
    // The names bound where the outermost `finally` clause around the code
    // in the loop starts to apply.
    entry: Option<HashSet<String>>,
    // The names that a `break` through that clause binds. The clause's code
    // joins every exit, so Rust cannot tell that they are bound after it.
    hidden: HashSet<String>,
}

// The exits recorded around a `finally` clause while it applies.
pub(super) struct Outside {
    bound: Option<HashSet<String>>,
    outermost: bool,
}

impl Exits {
    // Start code that a `finally` clause follows, with the names in `bound`.
    pub(super) fn enter_finally(&mut self, bound: &HashSet<String>) -> Outside {
        let outermost = self.entry.is_none();
        if outermost {
            self.entry = Some(bound.clone());
        }
        Outside {
            bound: self.bound.take(),
            outermost,
        }
    }

    // End that code, returning the names bound at every `break` in it.
    pub(super) fn leave_finally(&mut self, outside: Outside) -> Option<HashSet<String>> {
        if outside.outermost {
            self.entry = None;
        }
        mem::replace(&mut self.bound, outside.bound)
    }

    // Record the breaks that run a `finally` clause, which binds the names in
    // `clause` too.
    pub(super) fn join(&mut self, breaks: Option<HashSet<String>>, clause: &HashSet<String>) {
        if let Some(mut breaks) = breaks {
            breaks.extend(clause.iter().cloned());
            self.leave(&breaks);
        }
    }

    // Record a `break` where the names in `bound` are bound.
    fn leave(&mut self, bound: &HashSet<String>) {
        match &mut self.bound {
            Some(all) => all.retain(|name| bound.contains(name)),
            None => self.bound = Some(bound.clone()),
        }
        if let Some(entry) = &self.entry {
            self.hidden.extend(bound.difference(entry).cloned());
        }
    }
}

impl Head<'_> {
    // Evaluate the iterable into `items`, in a statement of its own that drops
    // its temporary values before the loop starts.
    pub(super) fn evaluate(&self) -> TokenStream {
        let iterable = &self.pass.items;
        let items = if self.awaited.is_some() {
            Operations::owned(quote!(#iterable))
        } else {
            Operations::owned(quote!(#iterable.into_iter()))
        };
        quote!(let items = #items;)
    }

    // Map each item lazily to the items `closure` returns for it.
    pub(super) fn flat_map(&self, closure: &TokenStream) -> TokenStream {
        let iterable = &self.pass.items;
        quote!(#iterable.into_iter().flat_map(#closure))
    }

    // Loop over the `items` that `evaluate` binds.
    pub(super) fn repeat(&self, label: Option<&Lifetime>, body: &TokenStream) -> TokenStream {
        match &self.awaited {
            Some(Awaited::Generator(awaited)) => {
                let label = label.map(|label| quote!(#label:));
                // Python releases the iterator before the `else` clause runs.
                quote!(#label loop { let item = #awaited; #body } drop(items);)
            }
            Some(Awaited::Custom { number, item }) => {
                let loop_label = label
                    .cloned()
                    .unwrap_or_else(|| unwind::label("a", *number));
                let attempt = unwind::try_label(*number);
                let next = unwind::label("next", *number);
                quote!(#loop_label: loop {
                    let item = #next: {
                        let raised: rt::Exception = #attempt: { break #next #item; };
                        if !raised.is(rt::ExceptionKind::StopAsyncIteration) {
                            return Err(raised);
                        }
                        break #loop_label;
                    };
                    #body
                } drop(items);)
            }
            None => {
                let label = label.map(|label| quote!(#label:));
                let items = Operations::iterator(quote!(items));
                quote!(#label for item in #items { #body })
            }
        }
    }
}

impl Emitter<'_, '_> {
    // Find the labels that the exits of a loop need, when it emits `loops`
    // nested Rust loops for `body`.
    pub(super) fn exits(
        &mut self,
        hir_body: &HirBody,
        loop_stmt: StmtId,
        has_orelse: bool,
        loops: usize,
    ) -> Exits {
        let info = hir_body.unwind().loop_info(loop_stmt);
        let block =
            (info.breaks && (loops > 1 || has_orelse)).then(|| unwind::loop_label(self.loop_depth));
        let next = if info.exits_from_else {
            Some(unwind::label("n", self.loop_depth))
        } else if info.continues_across_block || (block.is_none() && info.breaks_across_block) {
            let number = self.unwind_loops;
            self.unwind_loops += 1;
            Some(unwind::label("loop", number))
        } else {
            None
        };
        Exits {
            after: block.clone().or_else(|| next.clone()),
            block,
            next,
            ..Exits::default()
        }
    }

    // Zero iterations establish no bindings. Bind the item before the body.
    // A name that the body may leave deleted where it ends or continues is
    // unbound in later iterations and where the loop ends.
    pub(super) fn loop_body(
        &mut self,
        hir_body: &HirBody,
        body: &[Stmt],
        body_id: BlockId,
        exits: &mut Exits,
        prologue: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let model = &self.model;
        let deleted = deletions::in_loop(body, &|call| analysis::never(model, call));
        let before = self.bound.clone();
        mem::swap(&mut self.exits, exits);
        self.loop_depth += 1;
        self.unwind_frames.push(unwind::ActiveFrame::Loop);
        let code = self.capture(prologue).and_then(|mut code| {
            code.extend(self.block(hir_body, body_id)?);
            Ok(code)
        });
        self.unwind_frames.pop();
        self.loop_depth -= 1;
        mem::swap(&mut self.exits, exits);
        // A `finally` clause that a `break` runs can delete more names.
        if let Some(bound) = &mut exits.bound {
            bound.retain(|name| !deleted.broken.contains(name.as_str()));
        }
        self.bound = before;
        code
    }

    // Emit `loops` and the `else` clause that runs where they end without a
    // `break`. The code after them runs from there and from each `break`. A
    // loop that never ends has no clause.
    pub(super) fn finish_loop(
        &mut self,
        hir_body: &HirBody,
        loops: &TokenStream,
        exits: Exits,
        orelse: Option<BlockId>,
    ) -> Result<()> {
        let clause = match orelse {
            Some(orelse_id) => self.block(hir_body, orelse_id)?,
            None => TokenStream::new(),
        };
        let ends = orelse.is_some_and(|orelse_id| !hir_body.block(orelse_id).diverges);
        if let Some(broken) = exits.bound {
            if ends {
                self.bound.retain(|name| broken.contains(name));
            } else {
                self.bound = broken;
            }
        }
        for name in exits.hidden.intersection(&self.bound) {
            self.retry |= self.cells.insert(name.clone());
        }
        let label = exits.block.map(|label| quote!(#label:));
        self.push(if label.is_some() {
            quote!(#label { #loops #clause })
        } else {
            quote!(#loops #clause)
        });
        Ok(())
    }

    // Leave the innermost loop, whose later code sees only the names bound
    // where every `break` runs.
    pub(super) fn break_loop(&mut self) {
        self.exits.leave(&self.bound);
        let code = self.break_expr();
        self.push(quote!(#code;));
    }

    // Treat the names that `body` may leave deleted for its next iteration
    // as unbound.
    pub(super) fn forget_deleted(&mut self, body: &[Stmt]) {
        let model = &self.model;
        let deleted = deletions::in_loop(body, &|call| analysis::never(model, call));
        self.bound
            .retain(|name| !deleted.repeated.contains(name.as_str()));
    }

    pub(super) fn for_loop(
        &mut self,
        hir_body: &HirBody,
        stmt_id: StmtId,
        stmt: &StmtFor,
        body_id: BlockId,
        orelse_id: BlockId,
    ) -> Result<()> {
        let head = match stmt.iter.as_ref() {
            iter if stmt.is_async => self.async_head(iter, &stmt.target)?,
            Expr::Generator(generator) if !self.shared.stop_iteration => {
                return self.for_generator(hir_body, stmt_id, stmt, generator, body_id, orelse_id);
            }
            // An inlined loop lets a `StopIteration` from the element pass
            // unchanged, where Python makes it a `RuntimeError`. A stored
            // generator converts it.
            Expr::Generator(generator) => Head {
                pass: Pass {
                    items: self.stored_generator(generator)?,
                    item: RustType::Value,
                    fallible: true,
                },
                target: &stmt.target,
                awaited: None,
            },
            iter => self.head(iter, &stmt.target)?,
        };
        let mut exits = self.exits(hir_body, stmt_id, !stmt.orelse.is_empty(), 1);
        self.forget_deleted(&stmt.body);
        let body = self.loop_body(hir_body, &stmt.body, body_id, &mut exits, |scope| {
            scope.bind_head(&head)
        })?;
        let mut loops = head.evaluate();
        loops.extend(head.repeat(exits.next.as_ref(), &body));
        self.finish_loop(hir_body, &loops, exits, Some(orelse_id))
    }

    pub(super) fn while_loop(
        &mut self,
        hir_body: &HirBody,
        stmt_id: StmtId,
        stmt: &StmtWhile,
        body_id: BlockId,
        orelse_id: BlockId,
    ) -> Result<()> {
        // The test runs again after each iteration of the body.
        self.forget_deleted(&stmt.body);
        let endless = flow::is_true(&stmt.test);
        let orelse = (!endless).then_some(stmt.orelse.as_slice());
        let orelse_block = (!endless).then_some(orelse_id);
        let mut exits = self.exits(
            hir_body,
            stmt_id,
            orelse.is_some_and(|clause| !clause.is_empty()),
            1,
        );
        let before = self.bound.clone();
        self.loop_depth += 1;
        let test = self.condition(&stmt.test)?;
        self.loop_depth -= 1;
        self.bind_named(&before, &stmt.test, Some(true));
        let body = self.loop_body(hir_body, &stmt.body, body_id, &mut exits, |_| Ok(()))?;
        self.bind_named(&before, &stmt.test, Some(false));
        let label = exits.next.as_ref().map(|label| quote!(#label:));
        let loops = if endless {
            quote!(#label loop { #body })
        } else {
            quote!(#label while #test { #body })
        };
        self.finish_loop(hir_body, &loops, exits, orelse_block)
    }

    // Evaluate the iterable of `for target in iter` and start its pass.
    pub(super) fn head<'a>(&mut self, iter: &'a Expr, target: &'a Expr) -> Result<Head<'a>> {
        let Iterated { value, kind } = self.iterated(&super::operands::Operand::Expr(iter))?;
        // A number is copied out of the list in place, without boxing a
        // copy of the element first.
        if let Kind::Typed(List, _) = kind
            && let Expr::Name(_) = target
            && self.ty(target)?.is_numeric()
        {
            let pass = Pass {
                items: quote!(#value.iter_with(Value::to_number)),
                item: RustType::Number,
                fallible: true,
            };
            return Ok(Head {
                pass,
                target,
                awaited: None,
            });
        }
        let Some(pass) = self.pass(kind, value)? else {
            bail!("{}: unsupported iterable", self.location(iter.start()));
        };
        Ok(Head {
            pass,
            target,
            awaited: None,
        })
    }

    // Evaluate the iterable of `async for target in iter` and start its pass.
    // Each step awaits an item, and a `StopAsyncIteration` ends the pass. The
    // runtime steps a generator, and an iterator that can be one.
    pub(super) fn async_head<'a>(&mut self, iter: &'a Expr, target: &'a Expr) -> Result<Head<'a>> {
        let range = iter.range();
        let iterable = self.expr(iter)?;
        let (iterator, ty) = if iterable.1.receivers().is_some() {
            self.object_iterator(range, Dunder::AIter, iterable)?
        } else {
            let iterable = expr::boxed(iterable);
            (quote!(rt::aiter(#iterable)?), RustType::Value)
        };
        if ty.receivers().is_none() {
            return Ok(Head {
                pass: Pass {
                    items: expr::boxed((iterator, ty)),
                    item: RustType::Value,
                    fallible: false,
                },
                target,
                awaited: Some(Awaited::Generator(quote!(
                    match yields.next_item(&items).await? {
                        Some(item) => item,
                        None => break,
                    }
                ))),
            });
        }
        let (item, item_ty) = self.awaited_item(range, (quote!(items), ty))?;
        let number = self.tries;
        self.tries += 1;
        let pass = Pass {
            items: iterator,
            item: item_ty,
            fallible: false,
        };
        Ok(Head {
            pass,
            target,
            awaited: Some(Awaited::Custom { number, item }),
        })
    }

    pub(super) fn bind_head(&mut self, head: &Head) -> Result<()> {
        if head.pass.fallible {
            self.push(quote!(let item = item?;));
        }
        let ty = head.pass.item;
        if ty == RustType::Value {
            return self.bind_item(head.target);
        }
        if matches!(head.target, Expr::Tuple(_) | Expr::List(_)) {
            let item = expr::boxed((quote!(item), ty));
            self.push(quote!(let item = #item;));
            return self.bind_item(head.target);
        }
        self.assign_target(head.target, quote!(item), Source::Typed(ty))
    }

    pub(super) fn bind_item(&mut self, target: &Expr) -> Result<()> {
        if let Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) = target {
            self.unpack(elts, &quote!(item))
        } else {
            self.assign_target(target, quote!(item), Source::Boxed)
        }
    }

    // Emit a `range` call with positional arguments as a runtime range.
    pub(super) fn range(&mut self, call: &ExprCall) -> Result<TokenStream> {
        let (sequence, start, end, step) = self.range_parts(call)?;
        Ok(sequence.block(quote!(rt::range(#start, #end, #step))))
    }

    // Emit the operands of `range(...)`, and the start, end and step that the
    // range takes.
    pub(super) fn range_parts(
        &mut self,
        call: &ExprCall,
    ) -> Result<(Sequence, TokenStream, TokenStream, Literal)> {
        let args = call.arguments.args.as_ref();
        let (sequence, values) = match args {
            [end] => {
                self.integer_operands(&[Some(super::operands::Operand::Expr(end))], false, &[0])?
            }
            [start, end] | [start, end, _] => self.integer_operands(
                &[
                    Some(super::operands::Operand::Expr(start)),
                    Some(super::operands::Operand::Expr(end)),
                ],
                false,
                &[0, 1],
            )?,
            _ => bail!(
                "{}: expected one to three range arguments",
                self.location(call.start())
            ),
        };
        let (start, end) = match values.as_slice() {
            [end] => (quote!(PyInt::from(0)), end.clone()),
            [start, end] => (start.clone(), end.clone()),
            _ => unreachable!("one or two range operands"),
        };
        let step = match args {
            [_, _, step] => self.step(step)?,
            _ => 1,
        };
        Ok((sequence, start, end, Literal::i64_unsuffixed(step)))
    }

    fn step(&self, expr: &Expr) -> Result<i64> {
        let construct = match builtins::signed_literal(expr) {
            Some(value) if value != 0 && self.ty(expr)? == Int => return Ok(value),
            Some(0) => "`range` step of zero",
            _ => "`range` step other than a nonzero integer literal",
        };
        Err(Unsupported::operation(expr, construct))
    }
}
