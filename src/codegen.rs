//! Emit a standalone Rust program from ty's typed syntax tree.

mod expr;
mod functions;
mod loops;
mod scope;
mod stmt;

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};
use ruff_db::{parsed, system::SystemPath};
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::{Db as _, HasType, SemanticModel};

use self::scope::Local;
use crate::rust_type::{self, RustType};
use crate::{analysis, diagnostics, validation};

/// Generate a standalone Rust program for a typed Python file.
///
/// # Errors
///
/// Returns an error if the file cannot be loaded, ty reports a diagnostic,
/// or the program uses unsupported syntax or types.
pub fn emit_rust(path: &SystemPath) -> Result<String> {
    let (db, file) = analysis::open(path)?;
    let model = SemanticModel::new(&db, db.program_file(file));
    let parsed = parsed::parsed_module(&db, model.python_file()).load(&db);
    validation::validate(&model, path, &parsed)?;
    let mut emitter = Emitter {
        model,
        path,
        functions: HashMap::new(),
        returns: None,
        locals: HashMap::new(),
        bound: HashSet::new(),
        helpers: Helpers::default(),
        output: String::new(),
        indent: 0,
        loop_depth: 0,
    };
    let suite = parsed.suite();
    for stmt in suite {
        if let Stmt::FunctionDef(def) = stmt {
            emitter.declare(def)?;
        }
    }
    for stmt in suite {
        if let Stmt::FunctionDef(def) = stmt {
            emitter.function(def)?;
        }
    }
    let start = emitter.output.len();
    emitter.indent += 1;
    for stmt in suite {
        if !matches!(stmt, Stmt::FunctionDef(_)) {
            emitter.stmt(stmt)?;
        }
    }
    emitter.indent -= 1;
    emitter.finish_scope(start, "fn main() {", 0);
    if emitter.helpers.float {
        emitter
            .output
            .push_str(include_str!("codegen/templates/print_float.rs"));
    }
    if emitter.helpers.division {
        emitter
            .output
            .push_str(include_str!("codegen/templates/int_div.rs"));
    }
    if emitter.helpers.compare {
        emitter
            .output
            .push_str(include_str!("codegen/templates/compare.rs"));
    }
    Ok(emitter.output)
}

#[derive(Clone)]
struct Signature {
    id: String,
    params: Vec<RustType>,
    returns: RustType,
}

#[derive(Default)]
struct Helpers {
    float: bool,
    division: bool,
    compare: bool,
}

struct Emitter<'db> {
    model: SemanticModel<'db>,
    path: &'db SystemPath,
    functions: HashMap<String, Signature>,
    returns: Option<RustType>,
    locals: HashMap<String, Local>,
    bound: HashSet<String>,
    helpers: Helpers,
    output: String,
    indent: usize,
    loop_depth: usize,
}

impl Emitter<'_> {
    fn location(&self, offset: TextSize) -> String {
        let position = diagnostics::position(self.model.db(), self.model.file(), offset);
        format!("{}:{position}", self.path)
    }

    fn line(&mut self, text: &str) {
        self.output.push_str(&"    ".repeat(self.indent));
        self.output.push_str(text);
        self.output.push('\n');
    }

    fn ty(&self, expr: &Expr) -> Result<RustType> {
        let ty = expr
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(expr.start())))?;
        rust_type::to_rust_type(self.model.db(), &self.model.program_environment(), ty)
            .with_context(|| self.location(expr.start()))
    }
}
