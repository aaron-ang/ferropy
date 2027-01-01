//! Find the names that assignment expressions bind.

use std::collections::HashSet;

use ruff_python_ast::{
    BoolOp, Expr, ExprBoolOp, ExprIf, ExprName, Identifier, Pattern, Stmt, UnaryOp,
    visitor::{self, Visitor},
};

type Names<'e> = HashSet<&'e str>;

/// The names that assignment expressions in `expr` bind in its scope on
/// every path that evaluates it, or with `outcome` on every path that finds
/// it true or false.
///
/// A result that generated code computes before it tests it counts only the
/// names that every path binds, as Rust's initialization check does.
pub(crate) fn bound(expr: &Expr, outcome: Option<bool>) -> Names<'_> {
    let Outcomes { truthy, falsy } = outcomes(expr);
    match outcome {
        Some(true) => truthy,
        Some(false) => falsy,
        None => &truthy & &falsy,
    }
}

// The names bound on every path that finds an expression true, and on every
// path that finds it false.
struct Outcomes<'e> {
    truthy: Names<'e>,
    falsy: Names<'e>,
}

impl<'e> Outcomes<'e> {
    fn same(names: Names<'e>) -> Self {
        Self {
            truthy: names.clone(),
            falsy: names,
        }
    }
}

// Both outcomes come from one traversal, since a condition can nest deeply.
fn outcomes(expr: &Expr) -> Outcomes<'_> {
    Outcomes::same(match expr {
        Expr::BoolOp(boolean) => return boolean_outcomes(boolean),
        Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
            let Outcomes { truthy, falsy } = outcomes(&unary.operand);
            return Outcomes {
                truthy: falsy,
                falsy: truthy,
            };
        }
        Expr::Named(named) => {
            let mut found = bound(&named.value, None);
            found.extend(named.target.as_name_expr().map(|name| name.id.as_str()));
            found
        }
        Expr::If(ExprIf {
            test, body, orelse, ..
        }) => {
            let Outcomes {
                mut truthy,
                mut falsy,
            } = outcomes(test);
            truthy.extend(bound(body, None));
            falsy.extend(bound(orelse, None));
            &truthy & &falsy
        }
        // A chain stops at its first false comparison.
        Expr::Compare(compare) => compare.operands[..2]
            .iter()
            .flat_map(|operand| bound(operand, None))
            .collect(),
        // A comprehension may evaluate its element and conditions no times,
        // and its iterables cannot hold assignment expressions.
        Expr::ListComp(_) | Expr::SetComp(_) | Expr::DictComp(_) | Expr::Generator(_) => {
            Names::new()
        }
        // A lambda's defaults evaluate in the enclosing scope; its body has its own.
        Expr::Lambda(lambda) => {
            let mut children = Children(Names::new());
            if let Some(parameters) = lambda.parameters.as_deref() {
                children.visit_parameters(parameters);
            }
            children.0
        }
        _ => {
            let mut children = Children(Names::new());
            visitor::walk_expr(&mut children, expr);
            children.0
        }
    })
}

// `and` stops at its first false operand and `or` at its first true one.
fn boolean_outcomes(boolean: &ExprBoolOp) -> Outcomes<'_> {
    let and = boolean.op == BoolOp::And;
    let mut passed = Names::new();
    let mut stopped = None::<Names>;
    for value in &boolean.values {
        let Outcomes { truthy, falsy } = outcomes(value);
        let (pass, mut stop) = if and {
            (truthy, falsy)
        } else {
            (falsy, truthy)
        };
        stop.extend(&passed);
        stopped = Some(match stopped {
            Some(stopped) => &stopped & &stop,
            None => stop,
        });
        passed.extend(pass);
    }
    let stopped = stopped.unwrap_or_default();
    let (truthy, falsy) = if and {
        (passed, stopped)
    } else {
        (stopped, passed)
    };
    Outcomes { truthy, falsy }
}

struct Children<'e>(Names<'e>);

impl<'e> Visitor<'e> for Children<'e> {
    fn visit_expr(&mut self, expr: &'e Expr) {
        self.0.extend(bound(expr, None));
    }
}

/// The targets of the assignment expressions in `expr`, on any path, that
/// bind names in its scope. Those in a comprehension do, and those in a
/// lambda do not.
pub(crate) fn targets(expr: &Expr) -> Vec<&ExprName> {
    let mut targets = Targets(Vec::new());
    targets.visit_expr(expr);
    targets.0
}

/// The targets of the assignment expressions in `stmt`, outside the
/// statements nested in it.
pub(crate) fn header_targets(stmt: &Stmt) -> Vec<&ExprName> {
    let mut targets = Targets(Vec::new());
    visitor::walk_stmt(&mut targets, stmt);
    targets.0
}

/// The names that `pattern` binds.
pub(crate) fn captures(pattern: &Pattern) -> Vec<&Identifier> {
    struct Captures<'e>(Vec<&'e Identifier>);
    impl<'e> Visitor<'e> for Captures<'e> {
        fn visit_pattern(&mut self, pattern: &'e Pattern) {
            self.0.extend(pattern.capture_name());
            visitor::walk_pattern(self, pattern);
        }
    }
    let mut captures = Captures(Vec::new());
    captures.visit_pattern(pattern);
    captures.0
}

struct Targets<'e>(Vec<&'e ExprName>);

impl<'e> Visitor<'e> for Targets<'e> {
    fn visit_stmt(&mut self, _: &'e Stmt) {}

    fn visit_expr(&mut self, expr: &'e Expr) {
        match expr {
            Expr::Lambda(lambda) => {
                if let Some(parameters) = lambda.parameters.as_deref() {
                    self.visit_parameters(parameters);
                }
            }
            Expr::Named(named) => {
                self.0.extend(named.target.as_name_expr());
                self.visit_expr(&named.value);
            }
            _ => visitor::walk_expr(self, expr),
        }
    }
}

#[cfg(test)]
mod tests;
