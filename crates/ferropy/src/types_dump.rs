//! Lists every expression in a Python file with the type ty infers for it.

use anyhow::Result;
use ruff_db::parsed;
use ruff_db::source;
use ruff_db::system::SystemPath;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{Expr, PythonVersion};
use ruff_text_size::Ranged;
use ty_python_semantic::types::ProgramEnvironment;
use ty_python_semantic::{Db as _, HasType, SemanticModel};

use crate::{analysis, rust_type};

/// One expression and its inferred type, e.g. `("fib(i - 1)", "int")`.
#[derive(Debug, PartialEq, Eq)]
pub struct ExpressionType {
    /// Original Python text for this expression.
    pub source: String,
    /// Type displayed by ty, or `<no type>` when inference has no result.
    pub inferred_type: String,
    /// Rust type name, or the reason there is none, e.g. `Err(Dynamic)`.
    pub rust_type: String,
}

/// Collect expression types and mapping results in syntax tree traversal order.
///
/// # Errors
///
/// Returns an error if the analysis database cannot be initialized or the file
/// cannot be opened, or the Python release cannot be resolved. `python`
/// overrides the release inferred as in [`crate::codegen::emit_rust`], and any
/// release ty accepts is allowed. Unsupported types appear in the returned
/// records.
pub fn dump_types(path: &SystemPath, python: Option<PythonVersion>) -> Result<Vec<ExpressionType>> {
    let (db, file) = analysis::open(path, python, analysis::Purpose::Inspect)?;
    let model = SemanticModel::new(&db, db.program_file(file));
    let environment = ProgramEnvironment::from_program(model.program());
    let parsed = parsed::parsed_module(&db, model.python_file()).load(&db);
    let source = source::source_text(&db, file);

    let mut collector = ExpressionCollector {
        model: &model,
        environment: &environment,
        source: source.as_str(),
        found: Vec::new(),
    };
    collector.visit_body(parsed.suite());

    Ok(collector.found)
}

struct ExpressionCollector<'a, 'db> {
    model: &'a SemanticModel<'db>,
    environment: &'a ProgramEnvironment<'db>,
    source: &'a str,
    found: Vec<ExpressionType>,
}

impl<'ast> Visitor<'ast> for ExpressionCollector<'_, '_> {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        let db = self.model.db();
        let (inferred_type, rust_type) = match expr.inferred_type(self.model) {
            Some(ty) => (
                ty.display(db, self.environment).to_string(),
                match rust_type::to_rust_type(db, self.environment, ty) {
                    Ok(rust_type) => rust_type.to_string(),
                    Err(reason) => format!("Err({reason:?})"),
                },
            ),
            None => ("<no type>".to_string(), "Err(NoType)".to_string()),
        };
        self.found.push(ExpressionType {
            source: self.source[expr.range()].to_string(),
            inferred_type,
            rust_type,
        });
        visitor::walk_expr(self, expr);
    }
}

#[cfg(test)]
mod tests;
