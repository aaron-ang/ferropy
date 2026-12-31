//! The reads that an `__exit__` method can make of its parameters that have
//! no type of their own: `type[BaseException] | None` and `TracebackType |
//! None`. Each holds the exception that a `with` statement passes, or `None`,
//! so the method can only test it or pass it on.

use std::collections::HashSet;

use ruff_python_ast::{
    CmpOp, Expr, ExprCompare, ExprName, Stmt, StmtFunctionDef, UnaryOp,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};

// The reads of such parameters that are not allowed, each with its name.
pub(super) fn disallowed_reads(def: &StmtFunctionDef, names: &[&str]) -> Vec<(TextRange, String)> {
    let mut reads = Reads {
        names,
        allowed: HashSet::new(),
        uses: Vec::new(),
    };
    for stmt in &def.body {
        reads.visit_stmt(stmt);
    }
    reads
        .uses
        .into_iter()
        .filter(|name| !reads.allowed.contains(&name.range()))
        .map(|name| (name.range(), name.id.to_string()))
        .collect()
}

struct Reads<'a, 'n> {
    names: &'n [&'n str],
    allowed: HashSet<TextRange>,
    uses: Vec<&'a ExprName>,
}

impl Reads<'_, '_> {
    fn allow(&mut self, expr: &Expr) {
        if let Expr::Name(name) = expr {
            self.allowed.insert(name.range());
        }
    }

    // Allow the names whose value the result of a test shows: a test of a
    // name, of `is None`, or of `and`, `or` and `not` over those.
    fn test(&mut self, expr: &Expr) {
        match expr {
            Expr::Compare(compare) if is_none_test(compare) => self.allow(&compare.operands[0]),
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => self.test(&unary.operand),
            Expr::BoolOp(operation) => {
                for value in &operation.values {
                    self.test(value);
                }
            }
            _ => self.allow(expr),
        }
    }
}

fn is_none(expr: &Expr) -> bool {
    matches!(expr, Expr::NoneLiteral(_))
}

fn passes_on(expr: &Expr) -> bool {
    let Expr::Attribute(attr) = expr else {
        return false;
    };
    matches!(attr.attr.as_str(), "__exit__" | "__aexit__")
        && matches!(attr.value.as_ref(), Expr::Call(call)
            if matches!(call.func.as_ref(), Expr::Name(name) if name.id == "super"))
}

fn is_none_test(compare: &ExprCompare) -> bool {
    compare
        .ops
        .iter()
        .all(|op| matches!(op, CmpOp::Is | CmpOp::IsNot))
        && compare.operands.iter().skip(1).all(is_none)
}

impl<'a> Visitor<'a> for Reads<'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::If(branch) => self.test(&branch.test),
            Stmt::While(repeat) => self.test(&repeat.test),
            Stmt::Assert(assert) => self.test(&assert.test),
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) if self.names.contains(&name.id.as_str()) => self.uses.push(name),
            Expr::If(conditional) => self.test(&conditional.test),
            Expr::Compare(compare) if is_none_test(compare) => self.allow(&compare.operands[0]),
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => self.allow(&unary.operand),
            Expr::Call(call) if passes_on(&call.func) => {
                for argument in &call.arguments.args {
                    self.allow(argument);
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}
