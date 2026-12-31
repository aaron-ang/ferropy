//! Decide where control can go after a block, as Rust's checks see it: a
//! `while True` loop without a `break` becomes a `loop` that never ends.

use std::iter;

use ruff_python_ast::{
    ExceptHandler, Expr, Stmt, StmtFor, StmtMatch, StmtTry, StmtWhile, StmtWith, WithItem,
    helpers::Truthiness,
};
use ruff_text_size::Ranged;
use ty_python_semantic::SemanticModel;

use crate::analysis::{self, managers};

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

/// Report whether no path through `items`, the last ones of `statement`, and its
/// body reaches the end of the body.
pub(crate) fn diverges_within(
    model: &SemanticModel,
    statement: &StmtWith,
    items: &[WithItem],
) -> bool {
    diverges(model, &statement.body) && !suppresses(model, statement, items)
}

// Report whether a manager of `items`, which are in `statement`, can suppress an
// exception.
fn suppresses(model: &SemanticModel, statement: &StmtWith, items: &[WithItem]) -> bool {
    items
        .iter()
        .any(|item| managers::suppresses(model, &item.context_expr, statement.is_async))
}

fn terminates<'s>(
    model: &SemanticModel,
    body: impl IntoIterator<Item = &'s Stmt>,
    loop_exits: bool,
) -> bool {
    body.into_iter().any(|stmt| match stmt {
        _ if analysis::unreachable(model, stmt.range()) => true,
        Stmt::Return(_) | Stmt::Raise(_) => true,
        Stmt::Break(_) | Stmt::Continue(_) => loop_exits,
        Stmt::Assert(s) => is_false(&s.test),
        Stmt::Expr(s) => s.value.is_call_expr() && analysis::never(model, &s.value),
        Stmt::While(w) if is_true(&w.test) => !breaks(&w.body),
        // A loop that no `break` leaves runs its `else` clause.
        Stmt::For(StmtFor { body, orelse, .. }) | Stmt::While(StmtWhile { body, orelse, .. }) => {
            !breaks(body) && terminates(model, orelse, loop_exits)
        }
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
        Stmt::With(with) => {
            terminates(model, &with.body, loop_exits) && !suppresses(model, with, &with.items)
        }
        Stmt::Match(block) => {
            exhaustive(block)
                && block
                    .cases
                    .iter()
                    .all(|case| terminates(model, &case.body, loop_exits))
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

/// Report whether the last case of a `match` statement takes every subject
/// that reaches it.
pub(crate) fn exhaustive(block: &StmtMatch) -> bool {
    block
        .cases
        .last()
        .is_some_and(|case| case.guard.is_none() && case.pattern.is_irrefutable())
}

/// Report whether a loop's test is the literal `True`.
pub(crate) fn is_true(test: &Expr) -> bool {
    matches!(test, Expr::BooleanLiteral(b) if b.value)
}

/// Report whether a test is a literal that is false, such as `False` or `0`.
pub(crate) fn is_false(test: &Expr) -> bool {
    Truthiness::from_expr(test, |_| false).into_bool() == Some(false)
}

/// Report whether `body` breaks out of the loop around it, not a nested one.
pub(crate) fn breaks(body: &[Stmt]) -> bool {
    exits(body, &Stmt::is_break_stmt)
}

/// Report whether `body` continues the loop around it, not a nested one.
pub(crate) fn continues(body: &[Stmt]) -> bool {
    exits(body, &Stmt::is_continue_stmt)
}

/// Report whether the `else` clause of a loop in `body` breaks or continues
/// the loop that `body` runs in.
pub(crate) fn exits_from_else(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::For(StmtFor { orelse, .. }) | Stmt::While(StmtWhile { orelse, .. }) => {
            exits(orelse, &|stmt| {
                stmt.is_break_stmt() || stmt.is_continue_stmt()
            })
        }
        _ => blocks(stmt).into_iter().any(exits_from_else),
    })
}

// Report whether `body` holds an exit from its own loop, outside the loops
// nested in it. The `else` clause of a nested loop runs outside that loop.
fn exits(body: &[Stmt], exit: &dyn Fn(&Stmt) -> bool) -> bool {
    body.iter().any(|stmt| {
        exit(stmt)
            || match stmt {
                Stmt::For(StmtFor { orelse, .. }) | Stmt::While(StmtWhile { orelse, .. }) => {
                    exits(orelse, exit)
                }
                _ => blocks(stmt).into_iter().any(|body| exits(body, exit)),
            }
    })
}

/// The blocks of a compound statement that is not a loop, which run in the
/// loop around it.
pub(crate) fn blocks(stmt: &Stmt) -> Vec<&[Stmt]> {
    match stmt {
        Stmt::If(branch) => iter::once(&branch.body)
            .chain(branch.elif_else_clauses.iter().map(|clause| &clause.body))
            .map(|body| &body[..])
            .collect(),
        Stmt::With(with) => vec![&with.body],
        Stmt::Try(block) => {
            let handlers = block.handlers.iter().map(|handler| {
                let ExceptHandler::ExceptHandler(handler) = handler;
                handler.body.as_slice()
            });
            [&block.body, &block.orelse, &block.finalbody]
                .into_iter()
                .map(|body| &body[..])
                .chain(handlers)
                .collect()
        }
        Stmt::Match(block) => block
            .cases
            .iter()
            .map(|case| case.body.as_slice())
            .collect(),
        _ => Vec::new(),
    }
}
