//! The order in which `CPython` numbers the variables of a function.

use std::collections::BTreeSet;

use ruff_python_ast::{
    ExceptHandler, Expr, Stmt, StmtFunctionDef, StmtTry,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged as _, TextSize};

/// The names in `def`, a function without nested scopes: its parameters,
/// then the others in the order in which the compiler first reaches them.
/// Without the names that are not variables, this is `co_varnames`.
pub(super) fn names(def: &StmtFunctionDef) -> Vec<&str> {
    let mut order = Order::default();
    for param in def.parameters.iter_non_variadic_params() {
        order.name(param.name().as_str());
    }
    order.visit_body(&def.body);
    order.names
}

#[derive(Default)]
struct Order<'a> {
    names: Vec<&'a str>,
    seen: BTreeSet<&'a str>,
    // The loops and `finally` clauses around the code, innermost last.
    blocks: Vec<Block<'a>>,
    // Where the `finally` clauses compiled so far start. Another copy of one
    // adds no names.
    compiled: BTreeSet<TextSize>,
}

#[derive(Clone, Copy)]
enum Block<'a> {
    Loop,
    Finally(&'a [Stmt]),
}

impl<'a> Order<'a> {
    fn name(&mut self, name: &'a str) {
        if self.seen.insert(name) {
            self.names.push(name);
        }
    }

    // Compile the `finally` clauses that a jump runs as it leaves the blocks
    // from the innermost to the nearest loop, or every block if `returns`.
    fn leave(&mut self, returns: bool) {
        let blocks = self.blocks.clone();
        while let Some(block) = self.blocks.pop() {
            match block {
                Block::Loop if !returns => break,
                Block::Loop => {}
                Block::Finally(body) => self.finally(body),
            }
        }
        self.blocks = blocks;
    }

    fn finally(&mut self, body: &'a [Stmt]) {
        if self.compiled.insert(body[0].start()) {
            self.visit_body(body);
        }
    }

    fn try_statement(&mut self, stmt: &'a StmtTry) {
        let finally = !stmt.finalbody.is_empty();
        if finally {
            self.blocks.push(Block::Finally(&stmt.finalbody));
        }
        self.visit_body(&stmt.body);
        // The handlers come after the `else` clause.
        self.visit_body(&stmt.orelse);
        for handler in &stmt.handlers {
            self.visit_except_handler(handler);
        }
        if finally {
            self.blocks.pop();
            self.finally(&stmt.finalbody);
        }
    }
}

impl<'a> Visitor<'a> for Order<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Try(stmt) => self.try_statement(stmt),
            Stmt::For(stmt) => {
                self.visit_expr(&stmt.iter);
                self.blocks.push(Block::Loop);
                self.visit_expr(&stmt.target);
                self.visit_body(&stmt.body);
                self.blocks.pop();
                self.visit_body(&stmt.orelse);
            }
            Stmt::While(stmt) => {
                self.blocks.push(Block::Loop);
                self.visit_expr(&stmt.test);
                self.visit_body(&stmt.body);
                self.blocks.pop();
                self.visit_body(&stmt.orelse);
            }
            Stmt::Return(_) => {
                visitor::walk_stmt(self, stmt);
                self.leave(true);
            }
            Stmt::Break(_) | Stmt::Continue(_) => self.leave(false),
            Stmt::AugAssign(stmt) => {
                self.visit_expr(&stmt.target);
                self.visit_expr(&stmt.value);
            }
            // A function evaluates no annotation, and a name without a value
            // compiles to nothing.
            Stmt::AnnAssign(stmt) => match &stmt.value {
                Some(value) => {
                    self.visit_expr(value);
                    self.visit_expr(&stmt.target);
                }
                None if stmt.target.is_name_expr() => {}
                None => self.visit_expr(&stmt.target),
            },
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        if let Some(class) = &clause.type_ {
            self.visit_expr(class);
        }
        if let Some(name) = &clause.name {
            self.name(name);
        }
        self.visit_body(&clause.body);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) => self.name(&name.id),
            _ => visitor::walk_expr(self, expr),
        }
    }
}
