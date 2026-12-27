//! Reject the uses of a type alias that need the object it names.
//!
//! An alias has no native value, so only annotations can name it.

use ruff_python_ast::{
    Expr, Stmt, TypeParams,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::SemanticModel;

use crate::{
    analysis::{
        self,
        aliases::{self, TypeName},
    },
    diagnostics::Report,
    program::Program,
    syntax::Unsupported,
};

/// Report each value that reads a type alias in `suite`, the body of
/// `module`, and each alias whose own value does more than name types.
pub(super) fn check(program: &Program, module: usize, suite: &[Stmt], report: &mut Report) {
    let model = &program.modules[module].model;
    let mut reads = Reads {
        program,
        module,
        model,
        report,
    };
    reads.visit_body(suite);
}

struct Reads<'a, 'db> {
    program: &'a Program<'db>,
    module: usize,
    model: &'a SemanticModel<'db>,
    report: &'a mut Report,
}

impl Reads<'_, '_> {
    fn unsupported(&mut self, node: &impl Ranged, construct: String) {
        let message = Unsupported::new(construct, false).message();
        let file = self.model.file();
        self.report
            .add(file, node.range(), "unsupported-syntax", message);
    }
}

impl<'a> Visitor<'a> for Reads<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        match aliases::type_name(self.model, stmt) {
            Some(TypeName {
                name,
                value: Some(value),
            }) => {
                if !names_types(value) {
                    let construct = format!("type alias `{}` whose value runs code", name.id);
                    self.unsupported(value, construct);
                }
            }
            Some(_) => {}
            None => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_annotation(&mut self, _: &'a Expr) {}

    fn visit_type_params(&mut self, _: &'a TypeParams) {}

    fn visit_expr(&mut self, expr: &'a Expr) {
        if self.program.reads_alias(self.module, expr) {
            let construct = "a type alias used as a value".to_owned();
            self.unsupported(expr, construct);
            return;
        }
        visitor::walk_expr(self, expr);
    }
}

// Report whether evaluating `value` only reads names, attributes and
// literals and combines them into types.
fn names_types(value: &Expr) -> bool {
    match value {
        Expr::Name(_)
        | Expr::StringLiteral(_)
        | Expr::BytesLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::BooleanLiteral(_)
        | Expr::NoneLiteral(_)
        | Expr::EllipsisLiteral(_) => true,
        Expr::Attribute(attr) => names_types(&attr.value),
        Expr::Subscript(subscript) => {
            names_types(&subscript.value) && names_types(&subscript.slice)
        }
        Expr::BinOp(union) => names_types(&union.left) && names_types(&union.right),
        Expr::UnaryOp(unary) => unary.operand.is_number_literal_expr(),
        Expr::Tuple(tuple) => tuple.iter().all(names_types),
        Expr::List(list) => list.iter().all(names_types),
        _ => false,
    }
}
