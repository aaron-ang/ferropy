//! Emit a Rust program linked with ferropy-runtime from ty's typed syntax tree.

mod expr;
mod functions;
mod loops;
mod scope;
mod stmt;

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};
use ruff_db::{parsed, system::SystemPath};
use ruff_python_ast::{PythonVersion, Stmt};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::{Db as _, HasType, SemanticModel};

use self::scope::Local;
use crate::rust_type::{self, RustType};
use crate::{analysis, diagnostics, validation};

/// Generate a Rust program linked with ferropy-runtime for a typed Python file.
///
/// The program follows `python` when given. Otherwise ferropy infers the
/// release as ty does: from inline script metadata, the nearest `ty.toml` or
/// `pyproject.toml`, then the Python environment. Generation supports the
/// maintained `CPython` releases, 3.11 to 3.15.
///
/// # Errors
///
/// Returns an error if the file cannot be loaded, the Python release cannot be
/// resolved or is unsupported, ty reports a diagnostic, or the program uses unsupported syntax
/// or types.
pub fn emit_rust(path: &SystemPath, python: Option<PythonVersion>) -> Result<String> {
    let (db, file) = analysis::open(path, python, analysis::Purpose::Emit)?;
    let model = SemanticModel::new(&db, db.program_file(file));
    let parsed = parsed::parsed_module(&db, model.python_file()).load(&db);
    validation::validate(&model, path, &parsed)?;
    let mut emitter = Emitter {
        model,
        path,
        functions: HashMap::new(),
        returns: None,
        locals: HashMap::new(),
        widened: HashMap::new(),
        retry: false,
        bound: HashSet::new(),
        output: String::new(),
        indent: 0,
        loop_depth: 0,
        folding: false,
    };
    let suite = emitter.reachable(parsed.suite());
    for &stmt in &suite {
        if let Stmt::FunctionDef(def) = stmt {
            emitter.declare(def)?;
        }
    }
    for &stmt in &suite {
        if let Stmt::FunctionDef(def) = stmt {
            emitter.scope(|scope| scope.function(def))?;
        }
    }
    emitter.scope(|scope| {
        let start = scope.output.len();
        scope.indent += 1;
        for &stmt in &suite {
            if !matches!(stmt, Stmt::FunctionDef(_)) {
                scope.stmt(stmt)?;
            }
        }
        scope.line("Ok(())");
        scope.indent -= 1;
        scope.finish_scope(start, "fn run() -> rt::Result<()> {", 0);
        Ok(())
    })?;
    emitter.output.push_str(
        r#"
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
"#,
    );
    let used = identifiers(&emitter.output);
    let mut imports = vec!["self as rt"];
    for item in [
        "Complex64",
        "Op",
        "PyDict",
        "PyInt",
        "PyList",
        "PyNumber",
        "PyTuple",
        "Value",
    ] {
        if used.contains(item) {
            imports.push(item);
        }
    }
    // Operations whose results changed between releases read this constant.
    let python = if used.contains("PYTHON") {
        let (major, minor) = db.program().python_version(&db).as_tuple();
        format!("const PYTHON: rt::Python = rt::Python::V{major}_{minor};\n\n")
    } else {
        String::new()
    };
    Ok(format!(
        "use ferropy_runtime::{{{}}};\n\n{python}{}",
        imports.join(", "),
        emitter.output
    ))
}

// Collect identifiers outside string literals, so Python text such as
// "Open" cannot add an unused runtime import. Emitted literals use Rust's
// debug escapes and never contain raw strings.
fn identifiers(code: &str) -> HashSet<&str> {
    let mut found = HashSet::new();
    let mut chars = code.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c == '"' {
            while let Some((_, c)) = chars.next() {
                match c {
                    '\\' => {
                        chars.next();
                    }
                    '"' => break,
                    _ => {}
                }
            }
        } else if c.is_alphabetic() || c == '_' {
            let mut end = start + c.len_utf8();
            while let Some(&(i, c)) = chars.peek() {
                if !(c.is_alphanumeric() || c == '_') {
                    break;
                }
                end = i + c.len_utf8();
                chars.next();
            }
            found.insert(&code[start..end]);
        }
    }
    found
}

#[derive(Clone)]
struct Signature {
    id: String,
    params: Vec<RustType>,
    defaults: Vec<Option<String>>,
    returns: RustType,
}

struct Emitter<'db> {
    model: SemanticModel<'db>,
    path: &'db SystemPath,
    functions: HashMap<String, Signature>,
    returns: Option<RustType>,
    locals: HashMap<String, Local>,
    widened: HashMap<String, RustType>,
    retry: bool,
    bound: HashSet<String>,
    output: String,
    indent: usize,
    loop_depth: usize,
    // Set while emitting a constant expression that `CPython` folds, whose
    // operations create no objects at runtime.
    folding: bool,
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

    fn ty(&self, node: &(impl HasType + Ranged)) -> Result<RustType> {
        let ty = node
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(node.start())))?;
        rust_type::to_rust_type(self.model.db(), &self.model.program_environment(), ty)
            .with_context(|| self.location(node.start()))
    }
}
