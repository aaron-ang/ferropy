//! Decide where control can go after a block, as Rust's checks see it: a
//! `while True` loop without a `break` becomes a `loop` that never ends.

use ruff_python_ast::{ExceptHandler, Expr, Stmt, StmtTry};
use ruff_text_size::Ranged;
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
        Stmt::Try(clauses) => {
            terminates(model, &clauses.finalbody, loop_exits) || leaves(model, clauses, loop_exits)
        }
        _ => false,
    })
}

/// Report whether no path through the clauses of a `try` statement reaches
/// the end of its last clause before `finally`.
pub(crate) fn clauses_diverge(model: &SemanticModel, clauses: &StmtTry) -> bool {
    leaves(model, clauses, true)
}

fn leaves(model: &SemanticModel, clauses: &StmtTry, loop_exits: bool) -> bool {
    (terminates(model, &clauses.body, loop_exits) || terminates(model, &clauses.orelse, loop_exits))
        && clauses.handlers.iter().all(|handler| {
            let ExceptHandler::ExceptHandler(handler) = handler;
            terminates(model, &handler.body, loop_exits) || !runs(model, &handler.body)
        })
}

/// Report whether a clause can run, unless ty proves that nothing reaches it.
pub(crate) fn runs(model: &SemanticModel, clause: &[Stmt]) -> bool {
    clause
        .first()
        .is_some_and(|stmt| !analysis::unreachable(model, stmt.range()))
}

/// The bodies of the clauses that run before a `finally` clause.
pub(crate) fn clauses_before_finally(statement: &StmtTry) -> impl Iterator<Item = &[Stmt]> {
    let handlers = statement.handlers.iter().map(|handler| {
        let ExceptHandler::ExceptHandler(handler) = handler;
        &handler.body[..]
    });
    [&statement.body[..], &statement.orelse[..]]
        .into_iter()
        .chain(handlers)
}

fn is_true(test: &Expr) -> bool {
    matches!(test, Expr::BooleanLiteral(b) if b.value)
}

/// Report whether `body` breaks out of the loop around it, not a nested one.
pub(crate) fn breaks(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Break(_) => true,
        Stmt::If(branch) => {
            breaks(&branch.body)
                || branch
                    .elif_else_clauses
                    .iter()
                    .any(|clause| breaks(&clause.body))
        }
        Stmt::With(with) => breaks(&with.body),
        Stmt::Try(block) => {
            breaks(&block.body)
                || breaks(&block.orelse)
                || breaks(&block.finalbody)
                || block.handlers.iter().any(|handler| {
                    let ExceptHandler::ExceptHandler(handler) = handler;
                    breaks(&handler.body)
                })
        }
        Stmt::Match(block) => block.cases.iter().any(|case| breaks(&case.body)),
        _ => false,
    })
}
