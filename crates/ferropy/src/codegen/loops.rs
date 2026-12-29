use std::{collections::HashSet, mem};

use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, ExprList, ExprName, ExprTuple, Stmt, StmtFor, StmtWhile};
use ruff_text_size::Ranged;
use syn::Lifetime;

use super::{
    Emitter, Unsupported, expr,
    stmt::{self, Source},
    unwind,
};
use crate::analysis::{self, deletions, flow, ownership::Operations};
use crate::rust_type::RustType::{self, Dict, Int, List, Tuple};

// How a loop binds its target from each `item`.
enum Binding<'a> {
    Range(&'a ExprName),
    // A dict view or a set yields a result per item.
    Fallible,
    // A number copied out of a list.
    Number,
    // An item of a `str` or `bytes`, which has one type.
    Typed(RustType),
    Boxed,
}

// The head of a loop whose iterable is evaluated, ready to bind its target.
pub(super) struct Head<'a> {
    iterable: TokenStream,
    binding: Binding<'a>,
    target: &'a Expr,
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
        let iterable = &self.iterable;
        let items = Operations::owned(quote!(#iterable.into_iter()));
        quote!(let items = #items;)
    }

    // Map each item lazily to the items `closure` returns for it.
    pub(super) fn flat_map(&self, closure: &TokenStream) -> TokenStream {
        let iterable = &self.iterable;
        quote!(#iterable.into_iter().flat_map(#closure))
    }
}

// Loop over the `items` that `Head::evaluate` binds.
pub(super) fn repeat(label: Option<&Lifetime>, body: &TokenStream) -> TokenStream {
    let items = Operations::iterator(quote!(items));
    let label = label.map(|label| quote!(#label:));
    quote!(#label for item in #items { #body })
}

impl Emitter<'_, '_> {
    // Find the labels that the exits of a loop need, when it emits `loops`
    // nested Rust loops for `body`.
    pub(super) fn exits(&self, body: &[Stmt], orelse: &[Stmt], loops: usize) -> Exits {
        let block = (flow::breaks(body) && (loops > 1 || !orelse.is_empty()))
            .then(|| unwind::loop_label(self.loop_depth));
        let next = flow::exits_from_else(body).then(|| unwind::label("n", self.loop_depth));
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
        body: &[Stmt],
        exits: &mut Exits,
        prologue: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let model = &self.model;
        let deleted = deletions::in_loop(body, &|call| analysis::never(model, call));
        let before = self.bound.clone();
        mem::swap(&mut self.exits, exits);
        self.loop_depth += 1;
        let code = self.capture(prologue).and_then(|mut code| {
            code.extend(self.block(body)?);
            Ok(code)
        });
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
        loops: &TokenStream,
        exits: Exits,
        orelse: Option<&[Stmt]>,
    ) -> Result<()> {
        let clause = self.block(orelse.unwrap_or_default())?;
        let ends = orelse.is_some_and(|orelse| !flow::diverges(&self.model, orelse));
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
        let label = &self.exits.after;
        self.push(quote!(break #label;));
    }

    // Treat the names that `body` may leave deleted for its next iteration
    // as unbound.
    pub(super) fn forget_deleted(&mut self, body: &[Stmt]) {
        let model = &self.model;
        let deleted = deletions::in_loop(body, &|call| analysis::never(model, call));
        self.bound
            .retain(|name| !deleted.repeated.contains(name.as_str()));
    }

    pub(super) fn for_loop(&mut self, stmt: &StmtFor) -> Result<()> {
        if stmt.is_async {
            bail!("{}: async for is unsupported", self.location(stmt.start()));
        }
        let head = match stmt.iter.as_ref() {
            Expr::Generator(generator) if !self.shared.stop_iteration => {
                return self.for_generator(stmt, generator);
            }
            // An inlined loop lets a `StopIteration` from the element pass
            // unchanged, where Python makes it a `RuntimeError`. A stored
            // generator converts it.
            Expr::Generator(generator) => Head {
                iterable: self.stored_generator(generator)?,
                binding: Binding::Fallible,
                target: &stmt.target,
            },
            iter => self.head(iter, &stmt.target)?,
        };
        let mut exits = self.exits(&stmt.body, &stmt.orelse, 1);
        self.forget_deleted(&stmt.body);
        let body = self.loop_body(&stmt.body, &mut exits, |scope| scope.bind_head(&head))?;
        let mut loops = head.evaluate();
        loops.extend(repeat(exits.next.as_ref(), &body));
        self.finish_loop(&loops, exits, Some(&stmt.orelse))
    }

    pub(super) fn while_loop(&mut self, stmt: &StmtWhile) -> Result<()> {
        // The test runs again after each iteration of the body.
        self.forget_deleted(&stmt.body);
        let endless = flow::is_true(&stmt.test);
        let orelse = (!endless).then_some(stmt.orelse.as_slice());
        let mut exits = self.exits(&stmt.body, orelse.unwrap_or_default(), 1);
        let before = self.bound.clone();
        self.loop_depth += 1;
        let test = self.condition(&stmt.test)?;
        self.loop_depth -= 1;
        self.bind_named(&before, &stmt.test, Some(true));
        let body = self.loop_body(&stmt.body, &mut exits, |_| Ok(()))?;
        self.bind_named(&before, &stmt.test, Some(false));
        let label = exits.next.as_ref().map(|label| quote!(#label:));
        let loops = if endless {
            quote!(#label loop { #body })
        } else {
            quote!(#label while #test { #body })
        };
        self.finish_loop(&loops, exits, orelse)
    }

    // Evaluate the iterable of `for target in iter`.
    pub(super) fn head<'a>(&mut self, iter: &'a Expr, target: &'a Expr) -> Result<Head<'a>> {
        if let Expr::Call(call) = iter
            && analysis::builtin(&self.model, &call.func, "range")
        {
            return self.range_head(iter, target, call);
        }
        if let Expr::Generator(generator) = iter {
            return Ok(Head {
                iterable: self.generator_items(generator)?,
                binding: Binding::Fallible,
                target,
            });
        }
        if let Some((_, dict, view)) = self.dict_view(iter)? {
            let view = format_ident!("{view}");
            return Ok(Head {
                iterable: quote!(#dict.view(rt::View::#view)),
                binding: Binding::Fallible,
                target,
            });
        }
        if self.ty(iter).is_ok_and(|ty| ty == RustType::Iterable) {
            let (iterable, _) = self.borrowed(iter)?;
            return Ok(Head {
                iterable: quote!(#iterable.start()?),
                binding: Binding::Fallible,
                target,
            });
        }
        let (iterable, ty) = expr::started(self.expr(iter)?, self.shared.next_method);
        match ty {
            List | Tuple => {}
            RustType::Set | RustType::FrozenSet | RustType::Generator => {
                return Ok(Head {
                    iterable,
                    binding: Binding::Fallible,
                    target,
                });
            }
            _ if ty.receivers().is_some() => {
                let iterable = self.object_items(iter.range(), (iterable, ty))?;
                return Ok(Head {
                    iterable,
                    binding: Binding::Fallible,
                    target,
                });
            }
            RustType::String => {
                let iterable = stmt::ungroup(iterable);
                return Ok(Head {
                    iterable: quote!(rt::strings::characters(#iterable)),
                    binding: Binding::Typed(RustType::String),
                    target,
                });
            }
            RustType::Bytes => {
                return Ok(Head {
                    iterable: quote!(#iterable.integers()),
                    binding: Binding::Typed(Int),
                    target,
                });
            }
            _ => bail!(
                "{}: unsupported iterable {}",
                self.location(iter.start()),
                ty
            ),
        }
        // A number is copied out of the list in place, without boxing a
        // copy of the element first.
        if ty == List
            && let Expr::Name(_) = target
            && self.ty(target)?.is_numeric()
        {
            return Ok(Head {
                iterable: quote!(#iterable.iter_with(Value::to_number)),
                binding: Binding::Number,
                target,
            });
        }
        Ok(Head {
            iterable,
            binding: Binding::Boxed,
            target,
        })
    }

    pub(super) fn bind_head(&mut self, head: &Head) -> Result<()> {
        match head.binding {
            Binding::Range(name) => self.assign(name, quote!(item), Int),
            Binding::Fallible => {
                self.push(quote!(let item = item?;));
                self.bind_item(head.target)
            }
            Binding::Number => {
                self.push(quote!(let item = item?;));
                self.assign_target(head.target, quote!(item), Source::Typed(RustType::Number))
            }
            Binding::Typed(_) if matches!(head.target, Expr::Tuple(_) | Expr::List(_)) => {
                self.push(quote!(let item = Value::from(item);));
                self.bind_item(head.target)
            }
            Binding::Typed(ty) => self.assign_target(head.target, quote!(item), Source::Typed(ty)),
            Binding::Boxed => self.bind_item(head.target),
        }
    }

    // Find a dict or one of its views, returning the dict, its code and the
    // view's name.
    pub(super) fn dict_view<'e>(
        &mut self,
        iter: &'e Expr,
    ) -> Result<Option<(&'e Expr, TokenStream, &'static str)>> {
        if let Expr::Call(call) = iter
            && let Expr::Attribute(attr) = call.func.as_ref()
            && call.arguments.is_empty()
            && self.ty(attr.value.as_ref()).is_ok_and(|ty| ty == Dict)
        {
            let view = match attr.attr.as_str() {
                "keys" => "Keys",
                "values" => "Values",
                "items" => "Items",
                _ => return Ok(None),
            };
            return Ok(Some((&attr.value, self.borrowed(&attr.value)?.0, view)));
        }
        if self.ty(iter)? == Dict {
            return Ok(Some((iter, self.borrowed(iter)?.0, "Keys")));
        }
        Ok(None)
    }

    pub(super) fn bind_item(&mut self, target: &Expr) -> Result<()> {
        if let Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) = target {
            self.unpack(elts, &quote!(item))
        } else {
            self.assign_target(target, quote!(item), Source::Boxed)
        }
    }

    fn range_head<'a>(
        &mut self,
        iter: &Expr,
        target: &'a Expr,
        call: &ExprCall,
    ) -> Result<Head<'a>> {
        let Expr::Name(name) = target else {
            bail!(
                "{}: expected for name in range(...)",
                self.location(iter.start())
            );
        };
        if !call.arguments.keywords.is_empty() {
            bail!(
                "{}: range keywords are unsupported",
                self.location(call.start())
            );
        }
        // Python evaluates the bounds once, before the first iteration.
        Ok(Head {
            iterable: self.range(call)?,
            binding: Binding::Range(name),
            target,
        })
    }

    // Emit a `range` call with positional arguments as a runtime range.
    pub(super) fn range(&mut self, call: &ExprCall) -> Result<TokenStream> {
        let (bindings, start, end, step) = self.range_parts(call)?;
        if bindings.is_empty() {
            return Ok(quote!(rt::range(#start, #end, #step)));
        }
        Ok(quote!({ #(#bindings)* rt::range(#start, #end, #step) }))
    }

    // Emit the bindings of the operands of `range(...)`, and the start, end and
    // step that the range takes.
    pub(super) fn range_parts(
        &mut self,
        call: &ExprCall,
    ) -> Result<(Vec<TokenStream>, TokenStream, TokenStream, Literal)> {
        let args = call.arguments.args.as_ref();
        let (bindings, values) = match args {
            [end] => self.integer_operands(&[Some(end)], false, &[0])?,
            [start, end] | [start, end, _] => {
                self.integer_operands(&[Some(start), Some(end)], false, &[0, 1])?
            }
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
        Ok((bindings, start, end, Literal::i64_unsuffixed(step)))
    }

    fn step(&self, expr: &Expr) -> Result<i64> {
        let construct = match expr::signed_literal(expr) {
            Some(value) if value != 0 && self.ty(expr)? == Int => return Ok(value),
            Some(0) => "`range` step of zero",
            _ => "`range` step other than a nonzero integer literal",
        };
        Err(Unsupported::error(
            expr,
            "unsupported-operation",
            construct,
            false,
        ))
    }
}
