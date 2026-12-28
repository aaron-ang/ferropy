//! Lists every expression in a Python file with the type ty infers for it.

use std::mem;

use anyhow::Result;
use ruff_db::source;
use ruff_db::system::SystemPath;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{Expr, PythonVersion, Stmt};
use ruff_text_size::Ranged;
use ty_python_semantic::types::ProgramEnvironment;
use ty_python_semantic::{HasType, SemanticModel};

use crate::{
    analysis,
    program::Program,
    rust_type::{self, ClassTable},
};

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
    let program = Program::load(&db, file, path, "__main__", None);
    let module = &program.modules[0];
    let environment = module.model.program_environment();
    let source = source::source_text(&db, file);

    let mut collector = ExpressionCollector {
        model: &module.model,
        environment: &environment,
        source: source.as_str(),
        classes: &program.classes,
        class: None,
        found: Vec::new(),
    };
    collector.visit_body(module.parsed.suite());

    Ok(collector.found)
}

struct ExpressionCollector<'a, 'db> {
    model: &'a SemanticModel<'db>,
    environment: &'a ProgramEnvironment<'db>,
    source: &'a str,
    classes: &'a ClassTable,
    // The class whose body holds the code.
    class: Option<usize>,
    found: Vec<ExpressionType>,
}

impl<'ast> Visitor<'ast> for ExpressionCollector<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let Stmt::ClassDef(def) = stmt else {
            visitor::walk_stmt(self, stmt);
            return;
        };
        let class = self.classes.position(self.model.file(), def.name.start());
        let enclosing = mem::replace(&mut self.class, class);
        visitor::walk_stmt(self, stmt);
        self.class = enclosing;
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        let db = self.model.db();
        let classes = self.classes.scope(self.class);
        #[expect(clippy::disallowed_methods, reason = "the dump shows an alias by name")]
        let inferred = expr.inferred_type(self.model);
        let (inferred_type, rust_type) = match inferred {
            Some(ty) => (
                ty.display(db, self.environment).to_string(),
                match rust_type::to_rust_type(db, self.environment, classes, ty) {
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
