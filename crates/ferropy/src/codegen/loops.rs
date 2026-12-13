use anyhow::{Result, bail};
use ruff_python_ast::{Expr, ExprCall, Stmt, StmtFor};
use ruff_text_size::Ranged;

use super::{Emitter, expr, stmt::Source};
use crate::analysis;
use crate::rust_type::RustType::{self, Dict, Int, List, Tuple};

impl Emitter<'_> {
    // A loop can run zero times. Its assignments cannot establish a new
    // definitely bound name, and every assignment can run more than once.
    // The prologue advances the loop before the body, so `continue` cannot skip it.
    pub(super) fn loop_body(
        &mut self,
        body: &[Stmt],
        prologue: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let before = self.bound.clone();
        self.loop_depth += 1;
        self.indent += 1;
        prologue(self)?;
        self.indent -= 1;
        self.block(body)?;
        self.loop_depth -= 1;
        self.bound = before;
        self.line("}");
        Ok(())
    }

    pub(super) fn for_loop(&mut self, stmt: &StmtFor) -> Result<()> {
        if stmt.is_async || !stmt.orelse.is_empty() {
            bail!(
                "{}: async for and loop else are unsupported",
                self.location(stmt.start())
            );
        }
        if let Expr::Call(call) = stmt.iter.as_ref()
            && analysis::builtin(&self.model, call, "range")
        {
            return self.for_range(stmt, call);
        }
        self.line("{");
        self.indent += 1;
        if let Some((dict, view)) = self.dict_view(&stmt.iter)? {
            self.line(&format!(
                "let mut iterator = {dict}.view(rt::View::{view});"
            ));
            self.line("while let Some(item) = iterator.advance()? {");
            self.loop_body(&stmt.body, |scope| scope.bind_item(&stmt.target))?;
        } else {
            let (iterable, ty) = self.expr(&stmt.iter)?;
            match ty {
                List | Tuple => {}
                RustType::String => bail!(
                    "{}: iterating over strings is unsupported",
                    self.location(stmt.iter.start())
                ),
                _ => bail!(
                    "{}: unsupported iterable {}",
                    self.location(stmt.iter.start()),
                    ty.as_rust()
                ),
            }
            self.line(&format!("let iterable = {iterable};"));
            self.line("let mut index = 0usize;");
            // Reread the length on every step, as CPython's list iterator does.
            self.line("while let Some(item) = iterable.item(index) {");
            self.loop_body(&stmt.body, |scope| {
                scope.line("index += 1;");
                scope.bind_item(&stmt.target)
            })?;
        }
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    // Return the dict and view that a `for` header iterates, if any.
    fn dict_view(&mut self, iter: &Expr) -> Result<Option<(String, &'static str)>> {
        if let Expr::Call(call) = iter
            && let Expr::Attribute(attr) = call.func.as_ref()
            && call.arguments.is_empty()
            && self.ty(&attr.value)? == Dict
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
            self.unpack(&tuple.elts, "item")
        } else {
            self.assign_target(target, "item", Source::Boxed)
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
            [end] => ("PyInt::from(0)".to_string(), self.expected(end, Int)?, 1),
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
        let test = if step > 0 { "<" } else { ">" };
        // PyInt keeps arbitrary-precision bounds and the final increment exact.
        self.line("{");
        self.indent += 1;
        self.line(&format!("let (mut cursor, stop) = ({start}, {end});"));
        self.line(&format!("while cursor {test} stop {{"));
        self.loop_body(&stmt.body, |scope| {
            scope.assign(name, "cursor.clone()", Int)?;
            scope.line(&format!("cursor = cursor + PyInt::from({step}i64);"));
            Ok(())
        })?;
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    fn step(&self, expr: &Expr) -> Result<i64> {
        match expr::signed_literal(expr) {
            Some(0) => bail!("{}: range step cannot be zero", self.location(expr.start())),
            Some(value) if self.ty(expr)? == Int => Ok(value),
            _ => bail!(
                "{}: range step must be an integer literal",
                self.location(expr.start())
            ),
        }
    }
}
