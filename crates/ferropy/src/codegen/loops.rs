use std::{collections::HashSet, mem};

use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprCall, ExprList, ExprName, ExprTuple, Stmt, StmtFor,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use syn::Lifetime;

use super::{Emitter, Unsupported, expr, stmt::Source};
use crate::analysis::{self, ownership::Operations};
use crate::rust_type::RustType::{self, Dict, Int, List, Tuple};

// How a loop binds its target from each `item`.
enum Binding<'a> {
    Range(&'a ExprName),
    // A dict view or a set yields a result per item.
    Fallible,
    // A number copied out of a list.
    Number,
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
    // A name the body deletes may be unbound in any later iteration and
    // after the loop.
    pub(super) fn loop_body(
        &mut self,
        body: &[Stmt],
        label: Option<Lifetime>,
        prologue: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        self.forget_deleted(body);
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
        code
    }

    // Treat the names that `del` statements in `body` delete as unbound,
    // outside nested scopes.
    pub(super) fn forget_deleted(&mut self, body: &[Stmt]) {
        struct Deleted<'s>(HashSet<&'s str>);
        impl<'s> Deleted<'s> {
            fn target(&mut self, target: &'s Expr) {
                match target {
                    Expr::Name(name) => {
                        self.0.insert(name.id.as_str());
                    }
                    Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                        for element in elts {
                            self.target(element);
                        }
                    }
                    _ => {}
                }
            }
        }
        impl<'s> Visitor<'s> for Deleted<'s> {
            fn visit_stmt(&mut self, stmt: &'s Stmt) {
                match stmt {
                    Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                    Stmt::Delete(delete) => {
                        for target in &delete.targets {
                            self.target(target);
                        }
                    }
                    _ => visitor::walk_stmt(self, stmt),
                }
            }

            fn visit_expr(&mut self, _: &'s Expr) {}
        }
        let mut deleted = Deleted(HashSet::new());
        deleted.visit_body(body);
        self.bound.retain(|name| !deleted.0.contains(name.as_str()));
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
        if let Some((dict, view)) = self.dict_view(iter)? {
            let view = format_ident!("{view}");
            return Ok(Head {
                iterable: quote!(#dict.view(rt::View::#view)),
                binding: Binding::Fallible,
                target,
            });
        }
        let (iterable, ty) = self.expr(iter)?;
        match ty {
            List | Tuple => {}
            RustType::Set | RustType::FrozenSet => {
                return Ok(Head {
                    iterable,
                    binding: Binding::Fallible,
                    target,
                });
            }
            RustType::String => {
                return Err(Unsupported::error(
                    iter,
                    "unsupported-operation",
                    "iterating over a `str`",
                    true,
                ));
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
            Binding::Boxed => self.bind_item(head.target),
        }
    }

    fn dict_view(&mut self, iter: &Expr) -> Result<Option<(TokenStream, &'static str)>> {
        if let Expr::Call(call) = iter
            && let Expr::Attribute(attr) = call.func.as_ref()
            && call.arguments.is_empty()
            && self.ty(attr.value.as_ref())? == Dict
        {
            let view = match attr.attr.as_str() {
                "keys" => "Keys",
                "values" => "Values",
                "items" => "Items",
                _ => return Ok(None),
            };
            return Ok(Some((self.borrowed(&attr.value)?.0, view)));
        }
        if self.ty(iter)? == Dict {
            return Ok(Some((self.borrowed(iter)?.0, "Keys")));
        }
        Ok(None)
    }

    pub(super) fn bind_item(&mut self, target: &Expr) -> Result<()> {
        if let Expr::Tuple(tuple) = target {
            self.unpack(&tuple.elts, &quote!(item))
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
        // Python evaluates the bounds once, before the first iteration.
        let step = Literal::i64_unsuffixed(step);
        Ok(Head {
            iterable: quote!(rt::range(#start, #end, #step)),
            binding: Binding::Range(name),
            target,
        })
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
