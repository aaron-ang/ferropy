//! Emit statements and track which names are bound across branches.

use anyhow::{Result, bail};
use ruff_python_ast::{Expr, Stmt, StmtIf};
use ruff_text_size::Ranged;

use super::Emitter;
use crate::analysis;
use crate::rust_type::RustType;

impl Emitter<'_> {
    pub(super) fn block(&mut self, body: &[Stmt]) -> Result<()> {
        self.indent += 1;
        for stmt in body {
            self.stmt(stmt)?;
        }
        self.indent -= 1;
        Ok(())
    }

    fn condition(&mut self, expr: &Expr) -> Result<String> {
        let test = self.expected(expr, RustType::Bool)?;
        Ok(ungroup(&test).to_owned())
    }

    fn conditional(&mut self, branch: &StmtIf) -> Result<()> {
        let before = self.bound.clone();
        let test = self.condition(&branch.test)?;
        if let Expr::BooleanLiteral(literal) = branch.test.as_ref()
            && literal.value
            && branch.elif_else_clauses.is_empty()
        {
            self.line("{");
            self.block(&branch.body)?;
            self.line("}");
            return Ok(());
        }
        self.line(&format!("if {test} {{"));
        self.block(&branch.body)?;
        let mut after = (!always_returns(&branch.body)).then(|| self.bound.clone());
        let mut exhaustive = false;
        for clause in &branch.elif_else_clauses {
            self.bound.clone_from(&before);
            if let Some(test) = &clause.test {
                let test = self.condition(test)?;
                self.line(&format!("}} else if {test} {{"));
            } else {
                exhaustive = true;
                self.line("} else {");
            }
            self.block(&clause.body)?;
            if !always_returns(&clause.body) {
                after
                    .get_or_insert_with(|| self.bound.clone())
                    .retain(|name| self.bound.contains(name));
            }
        }
        self.line("}");
        self.bound = if exhaustive {
            after.unwrap_or(before)
        } else {
            before
        };
        Ok(())
    }

    pub(super) fn stmt(&mut self, stmt: &Stmt) -> Result<()> {
        match stmt {
            Stmt::Assign(assign) => {
                let [Expr::Name(name)] = assign.targets.as_slice() else {
                    bail!("{}: expected one name", self.location(stmt.start()))
                };
                let (value, ty) = self.expr(&assign.value)?;
                self.assign(name, &value, ty)?;
            }
            Stmt::AugAssign(assign) => {
                let Expr::Name(name) = assign.target.as_ref() else {
                    bail!("{}: expected local name", self.location(stmt.start()))
                };
                let left = self.expr(&assign.target)?;
                let right = self.expr(&assign.value)?;
                let (value, ty) = self.binary(&assign.target, left, assign.op, right)?;
                self.assign(name, &value, ty)?;
            }
            Stmt::For(stmt) => self.for_range(stmt)?,
            Stmt::While(stmt) => {
                if !stmt.orelse.is_empty() {
                    bail!("{}: loop else is unsupported", self.location(stmt.start()));
                }
                let test = self.condition(&stmt.test)?;
                if test == "true" {
                    self.line("loop {");
                } else {
                    self.line(&format!("while {test} {{"));
                }
                self.loop_body(&stmt.body, None)?;
            }
            Stmt::If(branch) => self.conditional(branch)?,
            Stmt::AnnAssign(assign) => {
                let (Expr::Name(name), Some(value)) =
                    (assign.target.as_ref(), assign.value.as_deref())
                else {
                    bail!(
                        "{}: expected initialized local",
                        self.location(stmt.start())
                    )
                };
                self.ty(&assign.annotation)?;
                let (value, ty) = self.expr(value)?;
                self.assign(name, &value, ty)?;
            }
            Stmt::Return(ret) => {
                let (Some(expr), Some(ty)) = (&ret.value, self.returns) else {
                    bail!(
                        "{}: expected a function return value",
                        self.location(stmt.start())
                    )
                };
                let value = self.expected(expr, ty)?;
                self.line(&format!("return Ok({value});"));
            }
            Stmt::Expr(s) if let Expr::Call(call) = s.value.as_ref() => {
                if !call.arguments.keywords.is_empty() {
                    bail!("{}: keyword arguments", self.location(stmt.start()))
                }
                if analysis::builtin(&self.model, call, "print") {
                    let [arg] = call.arguments.args.as_ref() else {
                        bail!(
                            "{}: expected one print argument",
                            self.location(stmt.start())
                        )
                    };
                    let (value, ty) = self.borrowed(arg)?;
                    // Python limits integer text to 4300 digits.
                    let printable = match ty {
                        RustType::Bool | RustType::F64 | RustType::Complex => {
                            format!("PyNumber::from({})", ungroup(&value))
                        }
                        RustType::Int | RustType::Number => format!("{value}.to_str()?"),
                        RustType::String => value,
                    };
                    self.line(&format!(r#"println!("{{}}", {printable});"#));
                } else {
                    let (value, _) = self.expr(&s.value)?;
                    self.line(&format!("{value};"));
                }
            }
            _ => bail!("{}: unsupported statement", self.location(stmt.start())),
        }
        Ok(())
    }
}

pub(super) fn always_returns(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Return(_) => true,
        // The subset has no `break`, so `while True` never falls through.
        Stmt::While(w) => matches!(w.test.as_ref(), Expr::BooleanLiteral(b) if b.value),
        Stmt::If(branch) => {
            if branch.elif_else_clauses.is_empty()
                && matches!(branch.test.as_ref(), Expr::BooleanLiteral(b) if b.value)
            {
                return always_returns(&branch.body);
            }
            always_returns(&branch.body)
                && branch
                    .elif_else_clauses
                    .last()
                    .is_some_and(|clause| clause.test.is_none())
                && branch
                    .elif_else_clauses
                    .iter()
                    .all(|clause| always_returns(&clause.body))
        }
        _ => false,
    })
}

// Generated binary, comparison and unary expressions have an outer grouping pair.
pub(super) fn ungroup(value: &str) -> &str {
    value
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(value)
}
