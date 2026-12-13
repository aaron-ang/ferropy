//! Emit a Rust program linked with ferropy-runtime from ty's typed syntax tree.

mod expr;
mod functions;
mod loops;
mod scope;
mod stmt;

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt,
};

use anyhow::{Context, Result, anyhow};
use ruff_db::{
    parsed::{self, ParsedModuleRef},
    system::SystemPath,
};
use ruff_python_ast::{Expr, PythonVersion, Stmt};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{Db as _, HasType, SemanticModel};

use self::scope::Local;
use crate::db::TranspilerDb;
use crate::diagnostics::{self, OutputFormat, Report};
use crate::program::Program;
use crate::rust_type::{self, RustType};
use crate::{analysis, syntax, validation};

/// Generate a Rust program linked with ferropy-runtime for a typed Python file.
///
/// The program follows `python` when given. Otherwise ferropy infers the
/// release as ty does: from inline script metadata, the nearest `ty.toml` or
/// `pyproject.toml`, then the Python environment. Generation supports the
/// maintained `CPython` releases, 3.11 to 3.15.
///
/// # Errors
///
/// Returns an error if the file cannot be loaded or the Python release cannot
/// be resolved or is unsupported. Returns a
/// [`Rejection`](crate::diagnostics::Rejection), rendered in `format`, if ty
/// reports a diagnostic or the program uses unsupported syntax or types.
pub fn emit_rust(
    path: &SystemPath,
    python: Option<PythonVersion>,
    format: OutputFormat,
) -> Result<String> {
    let (db, file) = analysis::open(path, python, analysis::Purpose::Emit)?;
    let program = Program::load(&db, file, path);
    validation::validate(&program).map_err(|report| report.render(&db, file, path, format))?;
    // The gate rejects imports of other modules, so the entry module is the
    // whole program.
    let model = SemanticModel::new(&db, db.program_file(file));
    let parsed = parsed::parsed_module(&db, model.python_file()).load(&db);
    // Rejections that depend on emitter state are reported like the gate's.
    // Any other emitter error means the gate missed a construct. ty's
    // warnings, which the gate let through, are shown with the rejections.
    let mut report = Report::from_ty_all(program.modules.iter().map(|module| &module.model));
    let (code, rejected) = emit(model, &program.modules[0].path, &parsed, &db)
        .context("internal error: the strict gate accepted a program that the emitter rejects")?;
    if rejected.is_empty() {
        return Ok(code);
    }
    for rejection in rejected {
        report.add(
            file,
            rejection.range,
            rejection.code,
            rejection.construct.message(),
        );
    }
    Err(report.render(&db, file, path, format).into())
}

// A statement the emitter cannot translate, for a reason the strict gate
// cannot see: the types of its operands or the names bound before it.
#[derive(Debug)]
struct Unsupported {
    range: TextRange,
    code: &'static str,
    construct: syntax::Unsupported,
}

impl Unsupported {
    // Reject `construct` at `node`, to be recorded by `checked`. The
    // message has the same form as the strict gate's.
    fn error(
        node: &impl Ranged,
        code: &'static str,
        construct: impl Into<String>,
        planned: bool,
    ) -> anyhow::Error {
        anyhow::Error::new(Self {
            range: node.range(),
            code,
            construct: syntax::Unsupported::new(construct, planned),
        })
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.construct.message())
    }
}

impl Error for Unsupported {}

fn emit(
    model: SemanticModel<'_>,
    path: &SystemPath,
    parsed: &ParsedModuleRef,
    db: &TranspilerDb,
) -> Result<(String, Vec<Unsupported>)> {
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
        rejected: Vec::new(),
        poisoned: HashSet::new(),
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
                scope.checked(stmt)?;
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
        let (major, minor) = db.program().python_version(db).as_tuple();
        format!("const PYTHON: rt::Python = rt::Python::V{major}_{minor};\n\n")
    } else {
        String::new()
    };
    let code = format!(
        "use ferropy_runtime::{{{}}};\n\n{python}{}",
        imports.join(", "),
        emitter.output
    );
    Ok((code, emitter.rejected))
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
    // Statements rejected so far, in the order the emitter reached them.
    rejected: Vec<Unsupported>,
    // Names that rejected statements assign, until another assignment
    // binds them. Reads of them take ty's type and emit a placeholder.
    poisoned: HashSet<String>,
}

impl Emitter<'_> {
    fn location(&self, offset: TextSize) -> String {
        let position = diagnostics::position(self.model.db(), self.model.file(), offset);
        format!("{}:{position}", self.path)
    }

    // Describe an expression's type as Python code would write it.
    fn python_type(&self, expr: &Expr) -> String {
        expr.inferred_type(&self.model).map_or_else(
            || "unknown".to_owned(),
            |ty| {
                ty.display(self.model.db(), &self.model.program_environment())
                    .to_string()
            },
        )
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
