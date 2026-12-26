//! Follow `del` statements through a loop body to find the names it may
//! leave unbound for the next iteration and after the loop.

use std::collections::HashSet;
use std::iter;

use ruff_python_ast::{
    Alias, ExceptHandler, Expr, ExprList, ExprTuple, Stmt, StmtAnnAssign, StmtFor, StmtWhile,
    visitor::{self, Visitor},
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
            exits.continues.extend(end);
        }
        exits.continues.extend(&repeated);
        if exits.continues == repeated {
            return Deleted {
                repeated,
                broken: exits.breaks,
            };
        }
        repeated = exits.continues;
    }
}

#[derive(Default)]
struct Exits<'s> {
    continues: Names<'s>,
    breaks: Names<'s>,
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
            exits.continues.extend(deleted);
            return None;
        }
        Stmt::Break(_) => {
            exits.breaks.extend(deleted);
            return None;
        }
        Stmt::Return(_) | Stmt::Raise(_) => return None,
        Stmt::Expr(s) if s.value.is_call_expr() && never(&s.value) => return None,
        Stmt::If(branch) => {
            let clauses = iter::once(&branch.body)
                .chain(branch.elif_else_clauses.iter().map(|clause| &clause.body));
            let mut after = None::<Names>;
            for body in clauses {
                if let Some(end) = block(body, deleted.clone(), exits, never) {
                    after.get_or_insert_default().extend(end);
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
        Stmt::For(StmtFor { body, orelse, .. }) | Stmt::While(StmtWhile { body, orelse, .. }) => {
            let inner = in_loop(body, never);
            let mut start = deleted.clone();
            start.extend(inner.repeated);
            if let Some(end) = block(orelse, start, exits, never) {
                deleted.extend(end);
            }
            deleted.extend(inner.broken);
        }
        Stmt::AnnAssign(StmtAnnAssign { value: None, .. }) => {}
        Stmt::FunctionDef(function) => {
            deleted.remove(function.name.as_str());
        }
        Stmt::ClassDef(class) => {
            deleted.remove(class.name.as_str());
        }
        Stmt::With(_) | Stmt::Try(_) | Stmt::Match(_) => {
            let mut nested = Nested(Names::new());
            visitor::walk_stmt(&mut nested, stmt);
            deleted.extend(nested.0);
            exits.continues.extend(&deleted);
            exits.breaks.extend(&deleted);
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

// The names that a simple statement binds in its own scope. A walrus in a
// comprehension also binds the enclosing scope, but missing a binding only
// keeps a name unbound.
struct Stores<'s>(Vec<&'s str>);

impl<'s> Visitor<'s> for Stores<'s> {
    fn visit_expr(&mut self, expr: &'s Expr) {
        match expr {
            Expr::Name(name) if name.ctx.is_store() => self.0.push(name.id.as_str()),
            Expr::Lambda(_)
            | Expr::ListComp(_)
            | Expr::SetComp(_)
            | Expr::DictComp(_)
            | Expr::Generator(_) => {}
            _ => visitor::walk_expr(self, expr),
        }
    }

    fn visit_alias(&mut self, alias: &'s Alias) {
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        self.0.push(name.split('.').next().unwrap_or_default());
    }
}

#[cfg(test)]
mod tests;
