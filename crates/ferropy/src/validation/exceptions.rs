//! Check `try`, `except` and `raise`.

use ruff_python_ast::{
    ExceptHandler, Expr, Stmt, StmtFor, StmtRaise, StmtTry, StmtWhile,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};

use ty_python_semantic::types::Type;

use super::Validator;
use crate::{
    analysis::{aliases::InferredType, classes::Lookup, exceptions},
    syntax::Unsupported,
};

impl<'a> Validator<'a, '_> {
    // Check the classes that an `except` clause matches, or that `method` of
    // an exception group matches, which takes a function too.
    pub(super) fn visit_caught_classes(&mut self, classes: &'a Expr, method: Option<&str>) {
        for class in exceptions::named(classes) {
            let builtin = self.exception_line(class);
            let unsupported = match builtin.as_deref() {
                Some([name, ..]) => {
                    let Some(planned) = exceptions::missing(name) else {
                        continue;
                    };
                    let construct = format!("matching an exception with `{name}`");
                    Unsupported::new(construct, planned)
                }
                _ if self.named_class(class).is_some() || self.reads_alias(class) => continue,
                _ => {
                    let function = class.is_lambda_expr()
                        || matches!(
                            class.inferred_type(self.model),
                            Some(Type::FunctionLiteral(_) | Type::Callable(_))
                        );
                    let construct = match method {
                        Some(method) if function => format!("`{method}` with a function"),
                        _ if self.takes_classes(class) => {
                            self.visit_expr(class);
                            continue;
                        }
                        _ => "matching an exception with a value other than a class or a tuple"
                            .to_owned(),
                    };
                    Unsupported::new(construct, true)
                }
            };
            self.unsupported(class.range(), &unsupported);
        }
    }

    // The built-in exception class that `expr` names, or reads through aliases,
    // followed by the classes it inherits from.
    pub(super) fn exception_line(&self, expr: &Expr) -> Option<Vec<&'static str>> {
        let (module, class) = self.program.builtin_source(self.module, expr)?;
        exceptions::builtin_line(&self.program.modules[module].model, class)
    }

    // Reject `expr` where it names a built-in exception class that the runtime
    // lacks, so that it is not a value. Report whether it does.
    pub(super) fn missing_exception(&mut self, expr: &Expr) -> bool {
        let line = self.exception_line(expr);
        let Some([name, ..]) = line.as_deref() else {
            return false;
        };
        let Some(planned) = exceptions::missing(name) else {
            return false;
        };
        let construct = format!("the exception class `{name}` as a value");
        self.unsupported(expr.range(), &Unsupported::new(construct, planned));
        true
    }

    // Report the group classes in `classes`, which `matcher` cannot match.
    pub(super) fn check_no_groups(&mut self, classes: &Expr, matcher: &str) {
        for class in exceptions::named(classes) {
            if let Some([name, ..]) = self.exception_line(class).as_deref()
                && exceptions::is_group(name)
            {
                let construct = format!("{matcher} `{name}`");
                self.unsupported(class.range(), &Unsupported::new(construct, false));
            } else if let Some(index) = self.named_class(class)
                && self.classes.is_group(index)
            {
                let name = &self.classes.entries[index].statement.name;
                let construct = format!("{matcher} `{name}`");
                self.unsupported(class.range(), &Unsupported::new(construct, false));
            }
        }
    }

    // Check a `try` statement. CPython's `finally` clause raises the pending
    // exception again for a `raise` without one, which the emitter does not.
    pub(super) fn visit_try(&mut self, clauses: &'a StmtTry) {
        self.visit_body(&clauses.body);
        let last = clauses.handlers.len().saturating_sub(1);
        for (index, handler) in clauses.handlers.iter().enumerate() {
            // Python raises `TypeError` where an `except*` clause names one.
            let ExceptHandler::ExceptHandler(clause) = handler;
            if let Some(classes) = clause.type_.as_deref().filter(|_| clauses.is_star) {
                self.check_no_groups(classes, "`except*` clause that catches");
            }
            // CPython raises `SyntaxError` for a bare `except:` that another clause follows.
            if clause.type_.is_none() && index < last {
                self.unsupported(
                    clause.range,
                    &Unsupported::new("a bare `except:` clause before another clause", false),
                );
            }
            // CPython raises `SyntaxError` for a jump that leaves an `except*` clause.
            if clauses.is_star {
                for (range, keyword) in leaving_jumps(&clause.body) {
                    self.unsupported(
                        range,
                        &Unsupported::new(format!("`{keyword}` in an `except*` clause"), false),
                    );
                }
            }
            self.visit_except_handler(handler);
        }
        self.visit_body(&clauses.orelse);
        self.clauses.push(Clause::Finally);
        self.visit_body(&clauses.finalbody);
        self.clauses.pop();
    }

    pub(super) fn visit_raise(&mut self, raise: &'a StmtRaise) {
        if raise.exc.is_none() && !matches!(self.clauses.last(), Some(Clause::Except)) {
            let construct = "`raise` without an exception outside an `except` clause";
            self.unsupported(raise.range(), &Unsupported::new(construct, true));
        }
        for exception in [&raise.exc, &raise.cause].into_iter().flatten() {
            self.visit_raised(exception);
        }
    }

    // Visit an expression that names or makes the exception that a `raise`
    // statement raises or gives as the cause, or that `throw` raises.
    pub(super) fn visit_raised(&mut self, exception: &'a Expr) {
        if let Some([class, ..]) = self.exception_line(exception).as_deref() {
            if let Some(planned) = exceptions::uncreatable(class) {
                let construct = format!("raising `{class}`");
                self.unsupported(exception.range(), &Unsupported::new(construct, planned));
            }
        } else if let Some(class) = self.named_class(exception) {
            if let Lookup::Function { def: Some(def), .. } = self.classes.lookup(class, "__init__")
                && def
                    .parameters
                    .iter_non_variadic_params()
                    .skip(1)
                    .any(|parameter| parameter.default.is_none())
            {
                let name = &self.classes.entries[class].statement.name;
                let construct = format!("raising `{name}` without the arguments that it needs");
                self.unsupported(exception.range(), &Unsupported::new(construct, false));
            }
        } else {
            self.visit_expr(exception);
        }
    }
}

/// The `break`, `continue` and `return` statements in `body` that leave it. A
/// loop or a function in `body` takes the jumps of its own.
pub(crate) fn leaving_jumps(body: &[Stmt]) -> Vec<(TextRange, &'static str)> {
    struct Jumps {
        found: Vec<(TextRange, &'static str)>,
        loops: usize,
    }
    impl<'a> Visitor<'a> for Jumps {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                Stmt::For(StmtFor { body, orelse, .. })
                | Stmt::While(StmtWhile { body, orelse, .. }) => {
                    self.loops += 1;
                    self.visit_body(body);
                    self.loops -= 1;
                    self.visit_body(orelse);
                }
                Stmt::Break(_) if self.loops == 0 => self.found.push((stmt.range(), "break")),
                Stmt::Continue(_) if self.loops == 0 => self.found.push((stmt.range(), "continue")),
                Stmt::Return(_) => self.found.push((stmt.range(), "return")),
                _ => visitor::walk_stmt(self, stmt),
            }
        }
    }
    let mut jumps = Jumps {
        found: Vec::new(),
        loops: 0,
    };
    jumps.visit_body(body);
    jumps.found
}

// A clause of a `try` statement that can run while an exception is handled.
#[derive(PartialEq)]
pub(super) enum Clause {
    Except,
    Finally,
}
