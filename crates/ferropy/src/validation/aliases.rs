//! Reject the uses of a type alias that need the object it names.
//!
//! An alias has no native value, so only annotations can name it, and code that
//! uses a class of the program, which ty finds through the alias.

use std::{mem, ptr};

use ruff_python_ast::{
    Expr, ExprCall, Operator, Stmt, StmtFunctionDef, TypeParams, helpers,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;

use crate::analysis::Model;
use crate::{
    analysis::{
        self, Annotations,
        aliases::{self, TypeName},
        classes::{generic_base, origin},
        dataclasses,
    },
    diagnostics::Report,
    hir::ops,
    program::Program,
    syntax::Unsupported,
};

/// Report each value that reads a type alias in `suite`, the body of
/// `module`, each alias or type variable whose own value does more than name
/// types, and each annotation whose metadata runs code to compare.
pub(super) fn check(program: &Program, module: usize, suite: &[Stmt], report: &mut Report) {
    let model = &program.modules[module].model;
    let version = model
        .program_file()
        .program(model.db())
        .python_version(model.db());
    let mut reads = Reads {
        program,
        module,
        model,
        annotations: analysis::annotations(suite, ops::from_python_version(version)),
        local: false,
        report,
    };
    reads.visit_body(suite);
}

struct Reads<'a, 'db> {
    program: &'a Program<'db>,
    module: usize,
    model: &'a Model<'db>,
    // When Python evaluates the annotations of the code being visited.
    annotations: Annotations,
    // Whether the code being visited is the body of a function.
    local: bool,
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
                let construct = format!("type alias `{}` whose value runs code", name.id);
                self.check_types(value, construct);
            }
            Some(TypeName { value: None, .. }) => {
                if let Stmt::Assign(assign) = stmt
                    && let Expr::Call(call) = assign.value.as_ref()
                {
                    self.check_type_variable(call);
                }
            }
            None => match stmt {
                Stmt::FunctionDef(def) => self.visit_function(def),
                // Python never evaluates the annotation of a local variable.
                Stmt::AnnAssign(assign) if self.local => {
                    if let Some(value) = &assign.value {
                        self.visit_expr(value);
                    }
                    self.visit_expr(&assign.target);
                }
                Stmt::ClassDef(class) => {
                    let local = mem::replace(&mut self.local, false);
                    let annotations = self.annotations;
                    // `dataclass` reads the annotations of the fields and of
                    // `__init__`.
                    let mut decorators = class.decorator_list.iter();
                    if annotations == Annotations::Deferred
                        && decorators.any(|item| dataclasses::is_dataclass(self.model, item))
                    {
                        self.annotations = Annotations::Evaluated;
                    }
                    visitor::walk_stmt(self, stmt);
                    self.annotations = annotations;
                    self.local = local;
                }
                _ => visitor::walk_stmt(self, stmt),
            },
        }
    }

    fn visit_annotation(&mut self, annotation: &'a Expr) {
        match self.annotations {
            Annotations::Evaluated => {
                self.check_types(annotation, "an annotation that runs code".to_owned());
            }
            // A nested function keeps the variables that its annotations name.
            Annotations::Deferred if self.local => {
                self.check_metadata(annotation);
            }
            Annotations::Deferred | Annotations::Postponed => {}
        }
    }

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
            if generic_base(model, expr) {
                self.check_metadata(&subscript.slice);
            } else {
                let construct = "a type argument that runs code".to_owned();
                self.check_types(&subscript.slice, construct);
            }
            return;
        }
        visitor::walk_expr(self, expr);
    }
}

impl Reads<'_, '_> {
    fn visit_function(&mut self, def: &StmtFunctionDef) {
        for decorator in &def.decorator_list {
            self.visit_decorator(decorator);
        }
        self.visit_parameters(&def.parameters);
        if let Some(returns) = &def.returns {
            self.visit_annotation(returns);
        }
        let local = mem::replace(&mut self.local, true);
        self.visit_body(&def.body);
        self.local = local;
    }

    // Check the constraints, the bound and the default of a type variable,
    // which Python evaluates when the call runs.
    fn check_type_variable(&mut self, call: &ExprCall) {
        let keywords = call.arguments.keywords.iter().map(|keyword| &keyword.value);
        for value in call.arguments.args.iter().chain(keywords) {
            let construct = "a type variable whose bound, constraint or default runs code";
            self.check_types(value, construct.to_owned());
        }
    }

    // Reject `value`, an expression for a type that Python evaluates and
    // native code leaves out, unless it only combines names and literals.
    fn check_types(&mut self, value: &Expr, construct: String) {
        if !self.check_metadata(value) && !names_types(self.model, value) {
            self.unsupported(value, construct);
        }
    }

    // Reject metadata of an `Annotated` type in `value` that is not a literal,
    // and report whether there is any. ty does not check what it is, and
    // `typing` hashes it, compares it and keeps it with the type.
    fn check_metadata(&mut self, value: &Expr) -> bool {
        let found = helpers::any_over_expr(value, |expr| {
            expr.as_subscript_expr().is_some_and(|subscript| {
                aliases::is_annotated(self.model, &subscript.value)
                    && subscript.slice.as_tuple_expr().is_some_and(|arguments| {
                        arguments.iter().skip(1).any(|item| !literal(item))
                    })
            })
        });
        if found {
            let construct = "`Annotated` metadata other than literals".to_owned();
            self.unsupported(value, construct);
        }
        found
    }
}

// Report whether evaluating `value` only reads names, attributes and literals
// and combines them into types.
fn names_types(model: &Model, value: &Expr) -> bool {
    let names = |value: &Expr| names_types(model, value);
    match value {
        Expr::Name(_) => true,
        Expr::Attribute(attr) => names(&attr.value),
        // Unpacking most other types raises, even where ty accepts it.
        Expr::Starred(starred) => starred.value.as_subscript_expr().is_some_and(|subscript| {
            analysis::builtin(model, &subscript.value, "tuple") && names(&subscript.slice)
        }),
        Expr::Subscript(subscript) => {
            matches!(*subscript.value, Expr::Name(_) | Expr::Attribute(_))
                && names(&subscript.value)
                && names(&subscript.slice)
        }
        Expr::BinOp(union) => {
            union.op == Operator::BitOr && names(&union.left) && names(&union.right)
        }
        Expr::Tuple(tuple) => tuple.iter().all(names),
        Expr::List(list) => list.iter().all(names),
        value => literal(value),
    }
}

fn literal(value: &Expr) -> bool {
    match value {
        Expr::UnaryOp(unary) => unary.operand.is_number_literal_expr(),
        Expr::Tuple(tuple) => tuple.iter().all(literal),
        value => value.is_literal_expr(),
    }
}
