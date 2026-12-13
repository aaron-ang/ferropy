use anyhow::{Result, bail};
use ruff_python_ast::{Expr, ExprName, Stmt, StmtFor};
use ruff_text_size::Ranged;

use super::{Emitter, expr};
use crate::analysis;
use crate::rust_type::RustType::I64;

impl Emitter<'_> {
    // A loop can run zero times. Its assignments cannot establish a new
    // definitely bound name, and every assignment can run more than once.
    pub(super) fn loop_body(
        &mut self,
        body: &[Stmt],
        counter: Option<(&ExprName, i64)>,
    ) -> Result<()> {
        let before = self.bound.clone();
        self.loop_depth += 1;
        if let Some((name, step)) = counter {
            self.indent += 1;
            self.assign(name, "cursor as i64", I64)?;
            self.line(&format!("cursor += {step}i128;"));
            self.indent -= 1;
        }
        self.block(body)?;
        self.loop_depth -= 1;
        self.bound = before;
        self.line("}");
        Ok(())
    }

    pub(super) fn for_range(&mut self, stmt: &StmtFor) -> Result<()> {
        let (Expr::Name(name), Expr::Call(call)) = (stmt.target.as_ref(), stmt.iter.as_ref())
        else {
            bail!(
                "{}: expected for name in range(...)",
                self.location(stmt.start())
            );
        };
        if stmt.is_async
            || !stmt.orelse.is_empty()
            || !analysis::builtin(&self.model, call, "range")
            || !call.arguments.keywords.is_empty()
        {
            bail!(
                "{}: expected builtin range without keywords or loop else",
                self.location(stmt.start())
            );
        }
        let (start, end, step) = match call.arguments.args.as_ref() {
            [end] => ("0i64".to_string(), self.expected(end, I64)?, 1),
            [start, end] => (self.expected(start, I64)?, self.expected(end, I64)?, 1),
            [start, end, step] => (
                self.expected(start, I64)?,
                self.expected(end, I64)?,
                self.step(step)?,
            ),
            _ => bail!(
                "{}: expected one to three range arguments",
                self.location(call.start())
            ),
        };
        let test = if step > 0 { "<" } else { ">" };
        // i128 keeps the final increment in bounds even across either i64 limit.
        self.line("{");
        self.indent += 1;
        self.line(&format!(
            "let (mut cursor, stop) = (i128::from({start}), i128::from({end}));"
        ));
        self.line(&format!("while cursor {test} stop {{"));
        self.loop_body(&stmt.body, Some((name, step)))?;
        self.indent -= 1;
        self.line("}");
        Ok(())
    }

    fn step(&self, expr: &Expr) -> Result<i64> {
        match expr::signed_literal(expr) {
            Some(0) => bail!("{}: range step cannot be zero", self.location(expr.start())),
            Some(value) if self.ty(expr)? == I64 => Ok(value),
            _ => bail!(
                "{}: range step must be an integer literal",
                self.location(expr.start())
            ),
        }
    }
}
