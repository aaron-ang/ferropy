//! Lists every expression in a Python file with the type ty infers for it.

use anyhow::Context;
use ruff_db::files::system_path_to_file;
use ruff_db::parsed::parsed_module;
use ruff_db::source::source_text;
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_python_ast::visitor::{Visitor, walk_expr};
use ruff_python_ast::{Expr, PythonVersion};
use ruff_text_size::Ranged;
use ty_python_semantic::types::ProgramEnvironment;
use ty_python_semantic::{Db as _, HasType, SemanticModel};

use crate::db::TranspilerDb;
use crate::rust_type::to_rust_type;

/// One expression and its inferred type, e.g. `("fib(i - 1)", "int")`.
#[derive(Debug, PartialEq, Eq)]
pub struct ExpressionType {
    pub source: String,
    pub inferred_type: String,
    /// Rust type name, or the reason there is none, e.g. `Err(Dynamic)`.
    pub rust_type: String,
}

pub fn dump_types(path: &SystemPath) -> anyhow::Result<Vec<ExpressionType>> {
    let absolute = std::fs::canonicalize(path).with_context(|| format!("Cannot open {path}"))?;
    let path = SystemPathBuf::from_path_buf(absolute)
        .map_err(|path| anyhow::anyhow!("Path is not valid UTF-8: {}", path.display()))?;
    let src_root = path
        .parent()
        .context("Python file must have a parent directory")?
        .to_path_buf();
    let db = TranspilerDb::new(src_root, PythonVersion::PY312)?;
    let file = system_path_to_file(&db, &path).with_context(|| format!("Cannot open {path}"))?;
    let model = SemanticModel::new(&db, db.program_file(file));
    let environment = ProgramEnvironment::from_program(model.program());
    let parsed = parsed_module(&db, model.python_file()).load(&db);
    let source = source_text(&db, file);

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
                match to_rust_type(db, self.environment, ty) {
                    Ok(rust_type) => rust_type.as_rust().to_string(),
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
        walk_expr(self, expr);
    }
}
