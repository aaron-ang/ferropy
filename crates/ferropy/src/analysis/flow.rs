//! Decide where control can go after a block, as Rust's checks see it: a
//! `while True` loop without a `break` becomes a `loop` that never ends.

use ruff_python_ast::{Expr, Stmt};
use ty_python_semantic::SemanticModel;

use crate::analysis;

/// Report whether every path through `body` returns from the function, raises
/// an exception or calls a function that never returns.
pub(crate) fn always_returns(model: &SemanticModel, body: &[Stmt]) -> bool {
    terminates(model, body, false)
}

/// Report whether no path through `body` reaches the next statement.
pub(crate) fn diverges<'s>(
    model: &SemanticModel,
    body: impl IntoIterator<Item = &'s Stmt>,
) -> bool {
    terminates(model, body, true)
}

fn terminates<'s>(
    model: &SemanticModel,
    body: impl IntoIterator<Item = &'s Stmt>,
    loop_exits: bool,
) -> bool {
    body.into_iter().any(|stmt| match stmt {
        Stmt::Return(_) | Stmt::Raise(_) => true,
        Stmt::Break(_) | Stmt::Continue(_) => loop_exits,
        Stmt::Expr(s) => s.value.is_call_expr() && analysis::never(model, &s.value),
        Stmt::While(w) => is_true(&w.test) && !breaks(&w.body),
        Stmt::If(branch) => {
            if branch.elif_else_clauses.is_empty() && is_true(&branch.test) {
                return terminates(model, &branch.body, loop_exits);
            }
            terminates(model, &branch.body, loop_exits)
                && branch
                    .elif_else_clauses
                    .last()
                    .is_some_and(|clause| clause.test.is_none())
                && branch
                    .elif_else_clauses
                    .iter()
                    .all(|clause| terminates(model, &clause.body, loop_exits))
        }
        _ => false,
    })
}

fn is_true(test: &Expr) -> bool {
    matches!(test, Expr::BooleanLiteral(b) if b.value)
}

// Find a `break` that exits the enclosing loop, not a nested one.
fn breaks(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Break(_) => true,
        Stmt::If(branch) => {
            breaks(&branch.body)
                || branch
                    .elif_else_clauses
                    .iter()
                    .any(|clause| breaks(&clause.body))
        }
        _ => false,
    })
}
