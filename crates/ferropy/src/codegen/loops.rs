use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, Stmt, StmtFor};
use ruff_text_size::Ranged;

use super::{Emitter, Unsupported, expr, stmt::Source};
use crate::analysis::{self, ownership::Operations};
use crate::rust_type::RustType::{self, Dict, Int, List, Tuple};

impl Emitter<'_, '_> {
    // Zero iterations establish no bindings. Bind the item before the body.
    pub(super) fn loop_body(
        &mut self,
        body: &[Stmt],
        prologue: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let before = self.bound.clone();
        self.loop_depth += 1;
        let mut code = self.capture(prologue)?;
        code.extend(self.block(body)?);
        self.loop_depth -= 1;
        self.bound = before;
        Ok(code)
    }

    pub(super) fn for_loop(&mut self, stmt: &StmtFor) -> Result<()> {
        if stmt.is_async || !stmt.orelse.is_empty() {
            bail!(
                "{}: async for and loop else are unsupported",
                self.location(stmt.start())
            );
        }
        if let Expr::Call(call) = stmt.iter.as_ref()
            && analysis::builtin(&self.model, &call.func, "range")
        {
            return self.for_range(stmt, call);
        }
        if let Some((dict, view)) = self.dict_view(&stmt.iter)? {
            let view = format_ident!("{view}");
            let body = self.loop_body(&stmt.body, |scope| {
                scope.push(quote!(let item = item?;));
                scope.bind_item(&stmt.target)
            })?;
            let iterable = Operations::iterator(quote!(#dict.view(rt::View::#view)));
            self.push(quote!(for item in #iterable { #body }));
            return Ok(());
        }
        let (iterable, ty) = self.expr(&stmt.iter)?;
        match ty {
            List | Tuple => {}
            RustType::String => {
                return Err(Unsupported::error(
                    &*stmt.iter,
                    "unsupported-operation",
                    "iterating over a `str`",
                    true,
                ));
            }
            _ => bail!(
                "{}: unsupported iterable {}",
                self.location(stmt.iter.start()),
                ty
            ),
        }
        // A number is copied out of the list in place, without boxing a
        // copy of the element first.
        if ty == List
            && let Expr::Name(_) = stmt.target.as_ref()
            && self.ty(stmt.target.as_ref())?.is_numeric()
        {
            let body = self.loop_body(&stmt.body, |scope| {
                scope.push(quote!(let item = item?;));
                scope.assign_target(&stmt.target, quote!(item), Source::Typed(RustType::Number))
            })?;
            let iterable = Operations::iterator(quote!(#iterable.iter_with(Value::to_number)));
            self.push(quote!(for item in #iterable { #body }));
            return Ok(());
        }
        let body = self.loop_body(&stmt.body, |scope| scope.bind_item(&stmt.target))?;
        let iterable = Operations::iterator(iterable);
        self.push(quote!(for item in #iterable { #body }));
        Ok(())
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

    fn bind_item(&mut self, target: &Expr) -> Result<()> {
        if let Expr::Tuple(tuple) = target {
            self.unpack(&tuple.elts, &quote!(item))
        } else {
            self.assign_target(target, quote!(item), Source::Boxed)
        }
    }

    fn for_range(&mut self, stmt: &StmtFor, call: &ExprCall) -> Result<()> {
        let Expr::Name(name) = stmt.target.as_ref() else {
            bail!(
                "{}: expected for name in range(...)",
                self.location(stmt.start())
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
        let body = self.loop_body(&stmt.body, |scope| scope.assign(name, quote!(item), Int))?;
        let iterable = Operations::iterator(quote!(rt::range(#start, #end, #step)));
        self.push(quote!(for item in #iterable { #body }));
        Ok(())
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
