//! Report assignment expressions in code that runs in another function.

use ruff_python_ast::{
    Expr, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::SemanticModel;

use crate::{analysis, diagnostics::Report, syntax::Unsupported};

/// Report every assignment expression in a generator expression, whose code
/// runs after its scope goes on.
pub(super) fn check(model: &SemanticModel, suite: &[Stmt], report: &mut Report) {
    let mut assignments = Assignments {
        model,
        report,
        within: None,
    };
    assignments.visit_body(suite);
}

struct Assignments<'a, 'db> {
    model: &'a SemanticModel<'db>,
    report: &'a mut Report,
    within: Option<&'static str>,
}

impl<'e> Visitor<'e> for Assignments<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'e Stmt) {
        if !analysis::unreachable(self.model, stmt.range()) {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'e Expr) {
        if analysis::unreachable(self.model, expr.range()) {
            return;
        }
        let outer = self.within;
        match expr {
            // Defaults evaluate in the enclosing scope; the body has its own.
            Expr::Lambda(lambda) => {
                if let Some(parameters) = lambda.parameters.as_deref() {
                    self.visit_parameters(parameters);
                }
                self.within = None;
                self.visit_expr(&lambda.body);
                self.within = outer;
                return;
            }
            Expr::Generator(_) => self.within = Some("a generator expression"),
            Expr::Named(_) if let Some(within) = self.within => {
                let construct = format!("assignment expression in {within}");
                self.report.add(
                    self.model.file(),
                    expr.range(),
                    "unsupported-syntax",
                    Unsupported::new(construct, false).message(),
                );
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
        self.within = outer;
    }
}
