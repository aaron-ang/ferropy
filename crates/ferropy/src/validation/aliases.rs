//! Reject the uses of a type alias that need the object it names.
//!
//! An alias has no native value, so only annotations can name it, and code that
//! uses a class of the program, which ty finds through the alias.

use std::ptr;

use ruff_python_ast::{
    Expr, ExprCall, Operator, Stmt, TypeParams,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::SemanticModel;

use crate::{
    analysis::{
        self,
        aliases::{self, InferredType, TypeName},
        classes::{Classes, generic_base, origin},
    },
    diagnostics::Report,
    program::Program,
    rust_type::{self, Held},
    syntax::Unsupported,
};

/// Report each value that reads a type alias in `suite`, the body of
/// `module`, and each alias or type variable whose own value does more than
/// name types.
pub(super) fn check(
    program: &Program,
    classes: &Classes,
    module: usize,
    suite: &[Stmt],
    report: &mut Report,
) {
    let model = &program.modules[module].model;
    let mut reads = Reads {
        program,
        classes,
        module,
        model,
        report,
    };
    reads.visit_body(suite);
}

struct Reads<'a, 'db> {
    program: &'a Program<'db>,
    classes: &'a Classes<'a, 'db>,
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
                if !self.names_types(value) {
                    let construct = format!("type alias `{}` whose value runs code", name.id);
                    self.unsupported(value, construct);
                }
            }
            Some(TypeName { value: None, .. }) => {
                if let Stmt::Assign(assign) = stmt
                    && let Expr::Call(call) = assign.value.as_ref()
                {
                    self.check_type_variable(call);
                }
            }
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
        let model = self.model;
        if let Expr::Subscript(subscript) = expr
            && (generic_base(model, expr) || !ptr::eq(origin(model, expr), expr))
        {
            if !generic_base(model, expr) && !self.names_types(&subscript.slice) {
                let construct = "a type argument that runs code".to_owned();
                self.unsupported(subscript.slice.as_ref(), construct);
            }
            return;
        }
        visitor::walk_expr(self, expr);
    }
}

impl Reads<'_, '_> {
    // Check the constraints, the bound and the default of a type variable,
    // which Python evaluates when the call runs.
    fn check_type_variable(&mut self, call: &ExprCall) {
        let keywords = call.arguments.keywords.iter().map(|keyword| &keyword.value);
        for value in call.arguments.args.iter().chain(keywords) {
            if !self.names_types(value) {
                let construct = "a type variable whose bound, constraint or default runs code";
                self.unsupported(value, construct.to_owned());
            }
        }
    }

    // Report whether evaluating `value` only reads names, attributes and
    // literals and combines them into types.
    fn names_types(&self, value: &Expr) -> bool {
        let names = |value: &Expr| self.names_types(value);
        match value {
            Expr::Name(_)
            | Expr::StringLiteral(_)
            | Expr::BytesLiteral(_)
            | Expr::NumberLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
            | Expr::EllipsisLiteral(_) => true,
            Expr::Attribute(attr) => names(&attr.value),
            Expr::Subscript(subscript) => {
                let annotated = aliases::is_annotated(self.model, &subscript.value);
                matches!(*subscript.value, Expr::Name(_) | Expr::Attribute(_))
                    && names(&subscript.value)
                    && match subscript.slice.as_ref() {
                        Expr::Tuple(tuple) if annotated => {
                            let mut arguments = tuple.iter();
                            arguments.next().is_none_or(names)
                                && arguments.all(|value| self.reads_metadata(value))
                        }
                        slice => names(slice),
                    }
            }
            Expr::BinOp(union) => {
                union.op == Operator::BitOr && names(&union.left) && names(&union.right)
            }
            Expr::UnaryOp(unary) => unary.operand.is_number_literal_expr(),
            Expr::Tuple(tuple) => tuple.iter().all(names),
            Expr::List(list) => list.iter().all(names),
            _ => false,
        }
    }

    // Report whether evaluating `value`, which `Annotated` attaches to a type,
    // only reads names and literals or combines them into types. ty does not
    // check that metadata is a type, so any other item or operator, or an
    // attribute of an object, runs code there.
    fn reads_metadata(&self, value: &Expr) -> bool {
        match value {
            Expr::Tuple(tuple) => {
                let mut items = tuple.iter();
                items.all(|item| self.reads_metadata(item))
            }
            Expr::List(list) => {
                let mut items = list.iter();
                items.all(|item| self.reads_metadata(item))
            }
            Expr::Name(_) => !self.compares_with_code(value),
            Expr::Attribute(attr) => {
                self.program.module_of(self.module, &attr.value).is_some()
                    && !self.compares_with_code(value)
            }
            Expr::Subscript(_) | Expr::BinOp(_) => {
                let ty = value.inferred_type(self.model);
                ty.is_some_and(|ty| aliases::is_type_object(self.model, ty))
                    && self.names_types(value)
            }
            value => self.names_types(value),
        }
    }

    // `typing` hashes the metadata to cache the type, and compares it to
    // remove duplicates from a union. Report whether that can run a method of
    // the program.
    fn compares_with_code(&self, value: &Expr) -> bool {
        let Some(ty) = value.inferred_type(self.model) else {
            return true;
        };
        let environment = self.model.program_environment();
        let table = &self.program.classes;
        let runs = |class| self.classes.compares_with_code(class);
        rust_type::holds_matching(
            self.model.db(),
            &environment,
            table.scope(None),
            ty,
            |held| match held {
                Held::Object(class) => table.family(class.index).any(runs),
                Held::Any | Held::Dynamic => (0..self.classes.entries.len()).any(runs),
            },
        )
    }
}
