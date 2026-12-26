//! Decide where control can go after a block, as Rust's checks see it: a
//! `while True` loop without a `break` becomes a `loop` that never ends.

use ruff_python_ast::{Expr, Stmt};

/// Report whether every path through `body` returns from the function or
/// raises an exception.
pub(crate) fn always_returns(body: &[Stmt]) -> bool {
    terminates(body, false)
}

/// Report whether no path through `body` reaches the next statement.
pub(crate) fn diverges(body: &[Stmt]) -> bool {
    terminates(body, true)
}

fn terminates(body: &[Stmt], loop_exits: bool) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Return(_) | Stmt::Raise(_) => true,
        Stmt::Break(_) | Stmt::Continue(_) => loop_exits,
        Stmt::While(w) => is_true(&w.test) && !breaks(&w.body),
        Stmt::If(branch) => {
            if branch.elif_else_clauses.is_empty() && is_true(&branch.test) {
                return terminates(&branch.body, loop_exits);
            }
            terminates(&branch.body, loop_exits)
                && branch
                    .elif_else_clauses
                    .last()
                    .is_some_and(|clause| clause.test.is_none())
                && branch
                    .elif_else_clauses
                    .iter()
                    .all(|clause| terminates(&clause.body, loop_exits))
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
