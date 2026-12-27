//! Follow `del` statements through a loop body to find the names it may
//! leave unbound for the next iteration and after the loop.

use std::collections::HashSet;
use std::iter;

use ruff_python_ast::{
    Alias, ExceptHandler, Expr, ExprList, ExprTuple, Identifier, Stmt, StmtAnnAssign, StmtFor,
    StmtTry, StmtWhile,
    visitor::{self, Visitor},
};

use crate::analysis::{
    flow::{self, clauses_before_finally},
    named,
};

type Names<'s> = HashSet<&'s str>;

/// The names that some path through a loop body deletes without binding
/// them again.
pub(crate) struct Deleted<'s> {
    /// Unbound where the body ends or continues: the next iteration, a
    /// `while` test and the code after the loop may see them unbound.
    pub(crate) repeated: Names<'s>,
    /// Unbound where the body breaks: only the code after the loop may see
    /// them unbound.
    pub(crate) broken: Names<'s>,
}

/// Find the names that `body`, run as a loop body any number of times, may
/// leave deleted, outside nested scopes. `never` tells whether a call never
/// returns.
pub(crate) fn in_loop<'s>(body: &'s [Stmt], never: &dyn Fn(&Expr) -> bool) -> Deleted<'s> {
    let mut repeated = Names::new();
    loop {
        let mut exits = Exits::default();
        if let Some(end) = block(body, repeated.clone(), &mut exits, never) {
            join(&mut exits.continues, end);
        }
        let mut continues = exits.continues.unwrap_or_default();
        continues.extend(&repeated);
        if continues == repeated {
            return Deleted {
                repeated,
                broken: exits.breaks.unwrap_or_default(),
            };
        }
        repeated = continues;
    }
}

/// Find the names that `body` deletes on some path, whether or not it binds
/// them again, outside nested scopes.
pub(crate) fn within(body: &[Stmt]) -> HashSet<&str> {
    let mut nested = Nested(Names::new());
    nested.visit_body(body);
    nested.0
}

// The names deleted where the loop body is left early, or `None` when no
// path does.
#[derive(Default)]
struct Exits<'s> {
    continues: Option<Names<'s>>,
    breaks: Option<Names<'s>>,
}

fn join<'s>(names: &mut Option<Names<'s>>, others: impl IntoIterator<Item = &'s str>) {
    names.get_or_insert_default().extend(others);
}

// Return the names deleted where `body` falls through, or `None` when no
// path does.
fn block<'s>(
    body: &'s [Stmt],
    mut deleted: Names<'s>,
    exits: &mut Exits<'s>,
    never: &dyn Fn(&Expr) -> bool,
) -> Option<Names<'s>> {
    for stmt in body {
        deleted = statement(stmt, deleted, exits, never)?;
    }
    Some(deleted)
}

fn statement<'s>(
    stmt: &'s Stmt,
    mut deleted: Names<'s>,
    exits: &mut Exits<'s>,
    never: &dyn Fn(&Expr) -> bool,
) -> Option<Names<'s>> {
    match stmt {
        Stmt::Delete(delete) => {
            for target in &delete.targets {
                delete_target(target, &mut deleted);
            }
        }
        Stmt::Continue(_) => {
            join(&mut exits.continues, deleted);
            return None;
        }
        Stmt::Break(_) => {
            join(&mut exits.breaks, deleted);
            return None;
        }
        Stmt::Return(_) | Stmt::Raise(_) => return None,
        Stmt::Assert(s) if flow::is_false(&s.test) => return None,
        Stmt::Assert(s) => deleted = without(&deleted, Some(&s.test), Some(true)),
        Stmt::Expr(s) if s.value.is_call_expr() && never(&s.value) => return None,
        Stmt::If(branch) => {
            let clauses = iter::once((Some(branch.test.as_ref()), &branch.body)).chain(
                branch
                    .elif_else_clauses
                    .iter()
                    .map(|clause| (clause.test.as_ref(), &clause.body)),
            );
            let mut after = None::<Names>;
            for (test, body) in clauses {
                let taken = without(&deleted, test, Some(true));
                deleted = without(&deleted, test, Some(false));
                if let Some(end) = block(body, taken, exits, never) {
                    join(&mut after, end);
                }
            }
            if branch
                .elif_else_clauses
                .last()
                .is_none_or(|clause| clause.test.is_some())
            {
                after.get_or_insert_default().extend(deleted);
            }
            return after;
        }
        Stmt::For(StmtFor {
            iter, body, orelse, ..
        }) => {
            deleted = without(&deleted, Some(iter), None);
            repeated(body, orelse, None, &mut deleted, exits, never);
        }
        Stmt::While(StmtWhile {
            test, body, orelse, ..
        }) => {
            deleted = without(&deleted, Some(test), None);
            repeated(body, orelse, Some(test), &mut deleted, exits, never);
        }
        Stmt::AnnAssign(StmtAnnAssign { value: None, .. }) => {}
        Stmt::FunctionDef(function) => {
            deleted.remove(function.name.as_str());
        }
        Stmt::ClassDef(class) => {
            deleted.remove(class.name.as_str());
        }
        Stmt::Try(clauses) => return try_statement(clauses, deleted, exits, never),
        Stmt::With(_) | Stmt::Match(_) => {
            let mut nested = Nested(Names::new());
            visitor::walk_stmt(&mut nested, stmt);
            deleted.extend(nested.0);
            join(&mut exits.continues, deleted.iter().copied());
            join(&mut exits.breaks, deleted.iter().copied());
        }
        _ => {
            let mut stores = Stores(Vec::new());
            stores.visit_stmt(stmt);
            for name in stores.0 {
                deleted.remove(name);
            }
        }
    }
    Some(deleted)
}

// Follow a nested loop, whose `test` runs again after each iteration.
fn repeated<'s>(
    body: &'s [Stmt],
    orelse: &'s [Stmt],
    test: Option<&'s Expr>,
    deleted: &mut Names<'s>,
    exits: &mut Exits<'s>,
    never: &dyn Fn(&Expr) -> bool,
) {
    let inner = in_loop(body, never);
    let mut start = deleted.clone();
    start.extend(inner.repeated);
    if let Some(end) = block(orelse, without(&start, test, Some(false)), exits, never) {
        deleted.extend(end);
    }
    deleted.extend(inner.broken);
}

// Drop the names that `test` binds wherever it has `outcome`.
fn without<'s>(deleted: &Names<'s>, test: Option<&'s Expr>, outcome: Option<bool>) -> Names<'s> {
    test.map_or_else(
        || deleted.clone(),
        |test| deleted - &named::bound(test, outcome),
    )
}

fn try_statement<'s>(
    clauses: &'s StmtTry,
    deleted: Names<'s>,
    exits: &mut Exits<'s>,
    never: &dyn Fn(&Expr) -> bool,
) -> Option<Names<'s>> {
    let mut inner = Exits::default();
    // An exception can leave the `try` clause between any two statements.
    let mut caught = deleted.clone();
    caught.extend(within(&clauses.body));
    let mut after = block(&clauses.body, deleted, &mut inner, never)
        .and_then(|end| block(&clauses.orelse, end, &mut inner, never));
    for ExceptHandler::ExceptHandler(handler) in &clauses.handlers {
        let name = handler.name.as_ref().map(Identifier::as_str);
        let mut jumps = Exits::default();
        if let Some(mut end) = block(&handler.body, caught.clone(), &mut jumps, never) {
            end.extend(name);
            after.get_or_insert_default().extend(end);
        }
        for (from, to) in [
            (jumps.continues, &mut inner.continues),
            (jumps.breaks, &mut inner.breaks),
        ] {
            if let Some(from) = from {
                join(to, from.into_iter().chain(name));
            }
        }
        if clauses.is_star {
            // A later clause can run after this one, wherever this one ends.
            caught.extend(within(&handler.body).into_iter().chain(name));
        }
    }
    // An exception that no clause catches runs the `finally` clause too, which
    // may jump back into the loop.
    let mut escaped = caught;
    for clause in clauses_before_finally(clauses) {
        escaped.extend(within(clause));
    }
    escaped.extend(clauses.handlers.iter().filter_map(|handler| {
        let ExceptHandler::ExceptHandler(handler) = handler;
        handler.name.as_ref().map(Identifier::as_str)
    }));
    block(&clauses.finalbody, escaped, exits, never);
    let mut finish = |deleted| block(&clauses.finalbody, deleted, exits, never);
    let continues = inner.continues.and_then(&mut finish);
    let breaks = inner.breaks.and_then(&mut finish);
    let end = after.and_then(finish);
    for (from, to) in [
        (continues, &mut exits.continues),
        (breaks, &mut exits.breaks),
    ] {
        if let Some(from) = from {
            join(to, from);
        }
    }
    end
}

fn delete_target<'s>(target: &'s Expr, deleted: &mut Names<'s>) {
    match target {
        Expr::Name(name) => {
            deleted.insert(name.id.as_str());
        }
        Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
            for element in elts {
                delete_target(element, deleted);
            }
        }
        _ => {}
    }
}

// The names that `del` statements nested in a statement delete, outside
// nested scopes.
struct Nested<'s>(Names<'s>);

impl<'s> Visitor<'s> for Nested<'s> {
    fn visit_stmt(&mut self, stmt: &'s Stmt) {
        match stmt {
            Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
            Stmt::Delete(delete) => {
                for target in &delete.targets {
                    delete_target(target, &mut self.0);
                }
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, _: &'s Expr) {}

    // A handler deletes the name it binds when it ends.
    fn visit_except_handler(&mut self, handler: &'s ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        if let Some(name) = &clause.name {
            self.0.insert(name.as_str());
        }
        visitor::walk_except_handler(self, handler);
    }
}

// The names that a simple statement binds in its own scope on every path.
struct Stores<'s>(Vec<&'s str>);

impl<'s> Visitor<'s> for Stores<'s> {
    fn visit_expr(&mut self, expr: &'s Expr) {
        match expr {
            Expr::Name(name) if name.ctx.is_store() => self.0.push(name.id.as_str()),
            Expr::Tuple(_) | Expr::List(_) | Expr::Starred(_) => visitor::walk_expr(self, expr),
            _ => self.0.extend(named::bound(expr, None)),
        }
    }

    fn visit_alias(&mut self, alias: &'s Alias) {
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        self.0.push(name.split('.').next().unwrap_or_default());
    }
}

#[cfg(test)]
mod tests;
