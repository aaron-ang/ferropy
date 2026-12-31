//! Reject tests of `hasattr` whose outcome ty wrongly takes to be known.
//!
//! ty holds that an object has every attribute that its class declares, so it
//! finds that code after a failed test of one never runs. It also keeps what a
//! test proved after `setattr` or `delattr` changes it.

use std::collections::HashSet;

use ruff_python_ast::{
    Expr, ExprCall, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::{Type, list_members};

use crate::{
    analysis::{self, aliases::InferredType, class_patterns, classes::Classes},
    diagnostics::Report,
    program::{Module, Program},
    rust_type,
    syntax::Unsupported,
};

/// Report the calls of `hasattr` that decide what runs, where an object may
/// lack an attribute that ty takes it to have.
pub(super) fn check(program: &Program, classes: &Classes, report: &mut Report) {
    for module in &program.modules {
        if !module.parsed.has_valid_syntax() {
            continue;
        }
        let mut tests = Tests {
            program,
            classes,
            module,
            class: None,
            values: HashSet::new(),
            report,
        };
        tests.visit_body(module.parsed.suite());
    }
}

struct Tests<'t, 'a, 'db> {
    program: &'t Program<'db>,
    classes: &'t Classes<'a, 'db>,
    module: &'t Module<'db>,
    class: Option<usize>,
    // The expressions whose result code only stores or passes on, which
    // narrows no variable.
    values: HashSet<TextRange>,
    report: &'t mut Report,
}

impl Tests<'_, '_, '_> {
    fn value(&mut self, expr: &Expr) {
        self.values.insert(expr.range());
    }

    fn test(&mut self, call: &ExprCall, object: &Expr, name: &Expr) {
        let model = &self.module.model;
        let db = model.db();
        // ty reports each error itself, and types nothing that never runs.
        let (Some(ty), Some(named)) = (object.inferred_type(model), name.inferred_type(model))
        else {
            return;
        };
        let construct = match name {
            Expr::StringLiteral(name) => {
                let name = name.value.to_str();
                // ty exports only the positive elements of an intersection.
                let text = ty.display(db, &model.program_environment()).to_string();
                if text.contains("<Protocol with members ") {
                    format!("another test for the attribute `{name}` of the same object")
                } else if self.lacks(ty, name) {
                    format!(
                        "test for the attribute `{name}`, which the class declares but an \
                         object may lack,"
                    )
                } else {
                    return;
                }
            }
            _ if matches!(named, Type::LiteralValue(_)) => {
                "test for an attribute whose name a variable with one known value gives".to_owned()
            }
            _ => return,
        };
        let message = Unsupported::new(construct, false).message();
        let file = model.file();
        self.report
            .add(file, call.range(), "unsupported-operation", message);
    }

    // Report whether an object of the type `ty` can lack the attribute `name`
    // that ty takes it to have.
    fn lacks(&self, ty: Type, name: &str) -> bool {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        rust_type::elements(db, ty).into_iter().any(|ty| {
            let Some((class, _)) = self.classes.exact(model, ty, self.class) else {
                return false;
            };
            // An assignment that ty finds unreachable declares the attribute
            // for ty alone.
            let mut members = list_members::all_members(db, &environment, ty).into_iter();
            (self.classes.declares(class, name) || members.any(|member| member.name == name))
                && !class_patterns::always(self.program, self.classes, class, name)
        })
    }
}

impl<'v> Visitor<'v> for Tests<'_, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'v Stmt) {
        if analysis::unreachable(&self.module.model, stmt.range()) {
            return;
        }
        let outer = self.class;
        match stmt {
            Stmt::ClassDef(class) => {
                self.class = Some(self.classes.defined_by(&self.module.model, class));
            }
            // ty narrows through a variable that holds the result of a test.
            Stmt::Assign(assign) if !assign.targets.iter().any(Expr::is_name_expr) => {
                self.value(&assign.value);
            }
            Stmt::Return(returned) => {
                if let Some(value) = &returned.value {
                    self.value(value);
                }
            }
            Stmt::Expr(statement) => self.value(&statement.value),
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        self.class = outer;
    }

    fn visit_expr(&mut self, expr: &'v Expr) {
        let model = &self.module.model;
        if let Expr::Call(call) = expr {
            if analysis::builtin(model, &call.func, "hasattr")
                && let [object, name] = call.arguments.args.as_ref()
                && !self.values.contains(&call.range())
            {
                self.test(call, object, name);
            }
            // ty narrows through `bool(test)`.
            if !analysis::builtin(model, &call.func, "bool") {
                let keywords = call.arguments.keywords.iter();
                let keywords = keywords.map(|keyword| &keyword.value);
                for argument in call.arguments.args.iter().chain(keywords) {
                    self.value(argument);
                }
            }
        }
        visitor::walk_expr(self, expr);
    }
}
