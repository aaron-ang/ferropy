//! Check all typed values before the emitter writes its first statement.

use ruff_db::{parsed::ParsedModuleRef, source, system::SystemPath};
use ruff_python_ast::{
    AnyParameterRef, Comprehension, Expr, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::{
    HasType, SemanticModel,
    types::{ProgramEnvironment, Type},
};

use crate::{
    analysis,
    diagnostics::Report,
    rust_type::{self, RustType, UnsupportedType},
};

pub(crate) fn validate(
    model: &SemanticModel,
    path: &SystemPath,
    parsed: &ParsedModuleRef,
) -> Result<(), Report> {
    let report = Report::from_ty(model, path);
    // Inference on parser recovery nodes can produce misleading secondary errors.
    if parsed.has_invalid_syntax() {
        return report.check();
    }
    let source = source::source_text(model.db(), model.file());
    let mut validator = Validator {
        model,
        path,
        source: source.as_str(),
        environment: model.program_environment(),
        report,
    };
    validator.visit_body(parsed.suite());
    validator.report.check()
}

struct Validator<'a, 'db> {
    model: &'a SemanticModel<'db>,
    path: &'a SystemPath,
    source: &'a str,
    environment: ProgramEnvironment<'db>,
    report: Report,
}

impl Validator<'_, '_> {
    fn visit_iteration(&mut self, iter: &Expr, target: &Expr) {
        if let Expr::Call(call) = iter
            && analysis::builtin(self.model, call, "range")
        {
            self.visit_arguments(&call.arguments);
        } else if let Some(dict) = self.dict_view(iter) {
            self.visit_expr(dict);
        } else {
            self.visit_expr(iter);
        }
        self.visit_expr(target);
    }

    // Return the dict of a `keys()`, `values()` or `items()` call.
    fn dict_view<'e>(&self, expr: &'e Expr) -> Option<&'e Expr> {
        let Expr::Call(call) = expr else {
            return None;
        };
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return None;
        };
        let ty = attr.value.inferred_type(self.model)?;
        let is_dict =
            rust_type::to_rust_type(self.model.db(), &self.environment, ty) == Ok(RustType::Dict);
        (is_dict
            && call.arguments.is_empty()
            && matches!(attr.attr.as_str(), "keys" | "values" | "items"))
        .then_some(attr.value.as_ref())
    }

    fn check_type(&mut self, expr: &Expr) {
        let db = self.model.db();
        let (code, reason) = match expr.inferred_type(self.model) {
            None => ("missing-type", "has no inferred type".to_owned()),
            Some(ty) => match rust_type::to_rust_type(db, &self.environment, ty) {
                Ok(_) => return,
                Err(UnsupportedType::Dynamic) => (
                    "dynamic-type",
                    format!("has type {}", ty.display(db, &self.environment)),
                ),
                Err(UnsupportedType::NotMapped(name)) => {
                    ("unsupported-type", format!("has type {name}"))
                }
            },
        };
        let text = &self.source[expr.range()];
        let message = format!("`{text}` {reason}")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        self.report
            .add(self.model, self.path, expr.range(), code, message);
    }
}

impl<'ast> Visitor<'ast> for Validator<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        match stmt {
            Stmt::FunctionDef(def) => {
                if def.returns.is_none() {
                    self.report.add(
                        self.model,
                        self.path,
                        def.range(),
                        "missing-annotation",
                        format!("unannotated return for `{}`", def.name),
                    );
                }
                for param in def.parameters.iter().map(AnyParameterRef::as_parameter) {
                    if param.annotation.is_none() {
                        self.report.add(
                            self.model,
                            self.path,
                            param.name.range(),
                            "missing-annotation",
                            format!("unannotated parameter `{}`", param.name),
                        );
                    }
                }
            }
            // Only discard the result type in these two statement contexts.
            Stmt::Expr(s)
                if let Expr::Call(call) = s.value.as_ref()
                    && analysis::builtin(self.model, call, "print") =>
            {
                self.visit_arguments(&call.arguments);
                return;
            }
            Stmt::For(s) => {
                self.visit_iteration(&s.iter, &s.target);
                self.visit_body(&s.body);
                self.visit_body(&s.orelse);
                return;
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_comprehension(&mut self, comprehension: &'ast Comprehension) {
        self.visit_iteration(&comprehension.iter, &comprehension.target);
        for condition in &comprehension.ifs {
            self.visit_expr(condition);
        }
    }

    fn visit_annotation(&mut self, expr: &'ast Expr) {
        // The annotation is a single type, including unions and generic arguments.
        self.check_type(expr);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        // The emitter replaces an operand that never runs with `unreachable!()`.
        if analysis::unreachable(self.model, expr.range()) {
            return;
        }
        // An unpacking target has no type of its own. Check each element instead.
        if let Expr::Tuple(tuple) = expr
            && tuple.ctx.is_store()
        {
            visitor::walk_expr(self, expr);
            return;
        }
        self.check_type(expr);
        if let Expr::Call(call) = expr {
            // Direct callee names and module qualifiers don't need scalar mappings.
            match call.func.as_ref() {
                Expr::Name(_) => {}
                Expr::Attribute(attr) => {
                    if !matches!(
                        attr.value.inferred_type(self.model),
                        Some(Type::ModuleLiteral(_))
                    ) {
                        self.visit_expr(&attr.value);
                    }
                }
                other => self.visit_expr(other),
            }
            self.visit_arguments(&call.arguments);
        } else {
            visitor::walk_expr(self, expr);
        }
    }
}
