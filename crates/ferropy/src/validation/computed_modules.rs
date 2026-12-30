//! Reject an attribute of a module that an expression computes, as in
//! `(a if test() else a).NAME`. Native code reads the attribute by path and
//! never evaluates the expression.

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    Expr, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::{SemanticModel, types::Type};

use crate::{
    analysis::{self, aliases::InferredType},
    diagnostics::Report,
    syntax::Unsupported,
};

/// Report each expression other than a module's name whose value is a module
/// that code reads an attribute of.
pub(super) fn check(model: &SemanticModel, parsed: &ParsedModuleRef, report: &mut Report) {
    Attributes { model, report }.visit_body(parsed.suite());
}

struct Attributes<'a, 'db> {
    model: &'a SemanticModel<'db>,
    report: &'a mut Report,
}

impl Attributes<'_, '_> {
    fn module(&self, expr: &Expr) -> bool {
        matches!(expr.inferred_type(self.model), Some(Type::ModuleLiteral(_)))
    }

    // Report whether `expr`, a module, is a name or an attribute of a module.
    fn named(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Name(_) => true,
            Expr::Attribute(attr) => self.module(&attr.value),
            _ => false,
        }
    }
}

impl<'e> Visitor<'e> for Attributes<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'e Stmt) {
        if !analysis::unreachable(self.model, stmt.range()) {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'e Expr) {
        if let Expr::Attribute(attr) = expr
            && self.module(&attr.value)
            && !self.named(&attr.value)
        {
            let construct = "an attribute of a module that an expression computes";
            self.report.add(
                self.model.file(),
                expr.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
        visitor::walk_expr(self, expr);
    }
}
