use std::mem;

use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, ExprList, ExprName, ExprTuple, Stmt, StmtFor};
use ruff_text_size::Ranged;
use syn::Lifetime;

use super::{
    Emitter, Unsupported, expr,
    stmt::{self, Source},
};
use crate::analysis::{self, deletions, ownership::Operations};
use crate::rust_type::RustType::{self, Dict, Int, List, Tuple};

// How a loop binds its target from each `item`.
enum Binding<'a> {
    Range(&'a ExprName),
    // A dict view or a set yields a result per item.
    Fallible,
    // A number copied out of a list.
    Number,
    // A one-character `String` taken from a `str`.
    Character,
    Boxed,
}

// The head of a loop whose iterable is evaluated, ready to bind its target.
pub(super) struct Head<'a> {
    iterable: TokenStream,
    binding: Binding<'a>,
    target: &'a Expr,
}

impl Head<'_> {
    pub(super) fn wrap(&self, label: Option<&Lifetime>, body: &TokenStream) -> TokenStream {
        let iterable = Operations::iterator(self.iterable.clone());
        let label = label.map(|label| quote!(#label:));
        quote!(#label for item in #iterable { #body })
    }

    // Map each item lazily to the items `closure` returns for it.
    pub(super) fn flat_map(&self, closure: &TokenStream) -> TokenStream {
        let iterable = &self.iterable;
        quote!(#iterable.into_iter().flat_map(#closure))
    }
}

impl Emitter<'_, '_> {
    // Zero iterations establish no bindings. Bind the item before the body.
    // A name that the body may leave deleted where it ends or continues is
    // unbound in later iterations and after the loop, and one it may leave
    // deleted where it breaks is unbound after the loop.
    pub(super) fn loop_body(
        &mut self,
        body: &[Stmt],
        label: Option<Lifetime>,
        prologue: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let model = &self.model;
        let deleted = deletions::in_loop(body, &|call| analysis::never(model, call));
        self.bound
            .retain(|name| !deleted.repeated.contains(name.as_str()));
        let before = self.bound.clone();
        let outer = mem::replace(&mut self.label, label);
        self.loop_depth += 1;
        let code = self.capture(prologue).and_then(|mut code| {
            code.extend(self.block(body)?);
            Ok(code)
        });
        self.loop_depth -= 1;
        self.label = outer;
        self.bound = before;
        self.bound
            .retain(|name| !deleted.broken.contains(name.as_str()));
        code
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
        if stmt.is_async || !stmt.orelse.is_empty() {
            bail!(
                "{}: async for and loop else are unsupported",
                self.location(stmt.start())
            );
        }
        if let Expr::Generator(generator) = stmt.iter.as_ref() {
            return self.for_generator(stmt, generator);
        }
        let head = self.head(&stmt.iter, &stmt.target)?;
        let body = self.loop_body(&stmt.body, None, |scope| scope.bind_head(&head))?;
        self.push(head.wrap(None, &body));
        Ok(())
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
                iterable: quote!(#iterable.iter()),
                binding: Binding::Fallible,
                target,
            });
        }
        let (iterable, ty) = self.expr(iter)?;
        match ty {
            List | Tuple => {}
            RustType::Set | RustType::FrozenSet | RustType::Generator => {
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
                    binding: Binding::Character,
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
            Binding::Character if matches!(head.target, Expr::Tuple(_) | Expr::List(_)) => {
                self.push(quote!(let item = Value::from(item);));
                self.bind_item(head.target)
            }
            Binding::Character => {
                self.assign_target(head.target, quote!(item), Source::Typed(RustType::String))
            }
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
        let (start, end, step) = match call.arguments.args.as_ref() {
            [end] => (quote!(PyInt::from(0)), self.expected(end, Int)?, 1),
            [start, end] => (self.expected(start, Int)?, self.expected(end, Int)?, 1),
            [start, end, step] => (
                self.expected(start, Int)?,
                self.expected(end, Int)?,
                self.step(step)?,
            ),
            _ => bail!(
                "{}: expected one to three range arguments",
                self.location(call.start())
            ),
        };
        let step = Literal::i64_unsuffixed(step);
        Ok(quote!(rt::range(#start, #end, #step)))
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
