//! Reject code that names `RecursionError`.
//!
//! A program built without `CPython` has no recursion limit, so it never raises
//! the error for a deep recursion. Code that names the error may rely on it, so
//! the program needs `CPython`, whose recursion guards also stop native functions.

use ruff_python_ast::{
    Expr, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::SemanticModel;

use crate::{
    analysis::{self, aliases::InferredType, exceptions},
    diagnostics::Report,
    syntax::Unsupported,
};

/// Report each expression in `suite` that is the class, under any name, or one
/// of its instances. ty gives the class the type of its instances where it
/// reads a type, as in an annotation.
pub(super) fn check(model: &SemanticModel, suite: &[Stmt], report: &mut Report) {
    Names { model, report }.visit_body(suite);
}

struct Names<'a, 'db> {
    model: &'a SemanticModel<'db>,
    report: &'a mut Report,
}

impl Visitor<'_> for Names<'_, '_> {
    fn visit_stmt(&mut self, stmt: &Stmt) {
        if !analysis::unreachable(self.model, stmt.range()) {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &Expr) {
        let context = match expr {
            Expr::Name(name) => Some(name.ctx),
            Expr::Attribute(attr) => Some(attr.ctx),
            Expr::StringLiteral(text) => {
                if let Some((quoted, model)) = self.model.enter_string_annotation(text) {
                    let mut names = Names {
                        model: &model,
                        report: self.report,
                    };
                    names.visit_expr(quoted.expr());
                }
                return;
            }
            _ => None,
        };
        if context.is_some_and(|context| context.is_load())
            && let Some(ty) = expr.inferred_type(self.model)
            && exceptions::nearest(self.model, ty) == Some("RecursionError")
        {
            let construct = "`RecursionError`, which native code does not raise for a deep \
                             recursion,";
            self.report.add(
                self.model.file(),
                expr.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
            return;
        }
        visitor::walk_expr(self, expr);
    }
}
