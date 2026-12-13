//! Emit a Rust program linked with ferropy-runtime from ty's typed syntax tree.

mod expr;
mod functions;
mod loops;
mod scope;
mod stmt;

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt::{self, Write as _},
};

use anyhow::{Context, Result, anyhow};
use ruff_db::{source, system::SystemPath};
use ruff_python_ast::{Expr, PythonVersion, Stmt};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{HasType, SemanticModel};

use self::scope::Local;
use crate::db::TranspilerDb;
use crate::diagnostics::{self, OutputFormat, Report};
use crate::program::Program;
use crate::rust_type::{self, RustType};
use crate::{analysis, syntax, validation};

/// Generate a Rust program linked with ferropy-runtime for a typed Python
/// program, given its entry file.
///
/// The program includes every first-party module the entry file reaches
/// through imports. The entry module becomes the crate root and every other
/// module an inline `mod` block, so the output is one Rust file.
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
/// reports a diagnostic or any module uses unsupported syntax or types. One
/// rejection covers every module.
pub fn emit_rust(
    path: &SystemPath,
    python: Option<PythonVersion>,
    format: OutputFormat,
) -> Result<String> {
    let (db, file) = analysis::open(path, python, analysis::Purpose::Emit)?;
    let program = Program::load(&db, file, path);
    let gate = validation::validate(&program);
    let add = |report: &mut Report, rejected: Vec<(usize, Unsupported)>| {
        for (module, rejection) in rejected {
            report.add(
                program.modules[module].model.file(),
                rejection.range,
                rejection.code,
                rejection.construct.message(),
            );
        }
    };
    let Err(mut report) = gate else {
        // Rejections that depend on emitter state are reported like the
        // gate's. Any other emitter error means the gate missed a construct.
        // ty's warnings, which the gate let through, are shown with the
        // rejections.
        let mut report = Report::from_ty_all(program.modules.iter().map(|module| &module.model));
        let gated = vec![Vec::new(); program.modules.len()];
        let (code, rejected) = emit(&program, &db, gated).context(
            "internal error: the strict gate accepted a program that the emitter rejects",
        )?;
        if rejected.is_empty() {
            return Ok(code);
        }
        add(&mut report, rejected);
        return Err(report.render(&db, file, path, format).into());
    };
    // Check the rest of a rejected program too, so one run reports the
    // emitter's rejections with the gate's. Parser recovery nodes have no
    // meaning to emit. The emitter does not report the statements that ty
    // or the gate rejected. If it fails outside a statement, the gate's
    // report stands alone.
    if !program
        .modules
        .iter()
        .any(|module| module.parsed.has_invalid_syntax())
    {
        let gated = program
            .modules
            .iter()
            .map(|module| report.ranges(module.model.file()).collect())
            .collect();
        if let Ok((_, rejected)) = emit(&program, &db, gated) {
            add(&mut report, rejected);
        }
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

// State that every module's emitter reads or extends.
struct Shared {
    // Each module's own functions.
    signatures: Vec<HashMap<String, Signature>>,
    // Module-level names kept as module state, with their slot and storage.
    globals: HashMap<(usize, String), (usize, RustType)>,
    // The number of slots each module has used.
    slots: HashMap<usize, usize>,
    // Whether a global's storage widened, which changes code already emitted
    // for other modules.
    retry: bool,
    // Each module's ranges that ty or the strict gate rejected.
    gated: Vec<Vec<TextRange>>,
}

// One module's emitted items, before its imports and globals are declared.
struct Emitted {
    body: String,
    rejected: Vec<Unsupported>,
}

fn emit(
    program: &Program,
    db: &TranspilerDb,
    gated: Vec<Vec<TextRange>>,
) -> Result<(String, Vec<(usize, Unsupported)>)> {
    let mut shared = Shared {
        signatures: Vec::new(),
        globals: HashMap::new(),
        slots: HashMap::new(),
        retry: false,
        gated,
    };
    // Constant sites must differ between modules, so each module numbers
    // them after the source text of the modules before it.
    let mut sites = Vec::new();
    let mut base = 0u32;
    for module in &program.modules {
        sites.push(base);
        let length = source::source_text(db, module.model.file()).len();
        base += u32::try_from(length).context("program source is too large")?;
    }
    for index in 0..program.modules.len() {
        let mut emitter = Emitter::new(program, index, &mut shared, HashMap::new(), 0);
        for stmt in emitter.reachable(program.modules[index].parsed.suite()) {
            if let Stmt::FunctionDef(def) = stmt {
                emitter.declare(def)?;
            }
        }
        let functions = emitter.functions;
        shared.signatures.push(functions);
    }
    // Widening a global changes how other modules read it, so emit every
    // module again until no storage widens. Each pass widens at least one
    // global up a finite lattice.
    let emitted = loop {
        shared.retry = false;
        let mut emitted = Vec::new();
        for (index, &base) in sites.iter().enumerate() {
            emitted.push(emit_module(program, index, &mut shared, base)?);
        }
        if !shared.retry {
            break emitted;
        }
    };
    let mut rejected = Vec::new();
    let mut texts = Vec::new();
    for (index, module) in emitted.into_iter().enumerate() {
        rejected.extend(module.rejected.into_iter().map(|r| (index, r)));
        texts.push(declare_globals(&shared, index, module.body));
    }
    let uses_python = texts
        .iter()
        .any(|text| identifiers(text).contains("PYTHON"));
    let mut code = String::new();
    for (index, text) in texts.into_iter().enumerate() {
        let mut preamble = runtime_imports(&text);
        if index == 0 {
            // Operations whose results changed between releases read this constant.
            if uses_python {
                let (major, minor) = db.program().python_version(db).as_tuple();
                writeln!(
                    preamble,
                    "const PYTHON: rt::Python = rt::Python::V{major}_{minor};\n"
                )?;
            }
            code.push_str(&preamble);
            code.push_str(&text);
        } else {
            if identifiers(&text).contains("PYTHON") {
                preamble.push_str("use crate::PYTHON;\n\n");
            }
            writeln!(code, "\n// `{}`", program.modules[index].name)?;
            writeln!(code, "mod m{index} {{")?;
            for line in preamble.lines().chain(text.lines()) {
                if !line.is_empty() {
                    code.push_str("    ");
                }
                code.push_str(line);
                code.push('\n');
            }
            code.push_str("}\n");
        }
    }
    Ok((code, rejected))
}

fn emit_module(program: &Program, index: usize, shared: &mut Shared, base: u32) -> Result<Emitted> {
    let functions = imported_functions(program, index, shared);
    let mut emitter = Emitter::new(program, index, shared, functions, base);
    let suite = emitter.reachable(program.modules[index].parsed.suite());
    for &stmt in &suite {
        if let Stmt::FunctionDef(def) = stmt {
            emitter.scope(|scope| scope.function(def))?;
        }
    }
    let entry = index == 0;
    emitter.scope(|scope| {
        let start = scope.output.len();
        scope.indent += 1;
        if !entry {
            // Python runs a module's code on its first import only.
            scope
                .line("thread_local! { static MODULE: rt::Module = const { rt::Module::new() }; }");
            scope.line("if !rt::Module::start(&MODULE) {");
            scope.line("    return Ok(());");
            scope.line("}");
        }
        for &stmt in &suite {
            if !matches!(stmt, Stmt::FunctionDef(_)) {
                scope.checked(stmt)?;
            }
        }
        scope.line("Ok(())");
        scope.indent -= 1;
        let header = if entry {
            "fn run() -> rt::Result<()> {"
        } else {
            "pub(crate) fn run() -> rt::Result<()> {"
        };
        scope.finish_scope(start, header, 0);
        Ok(())
    })?;
    if entry {
        emitter.output.push_str(
            r#"
fn main() {
    if let Err(error) = run() {
        rt::eprintln!("{error}");
        std::process::exit(1);
    }
}
"#,
        );
    }
    Ok(Emitted {
        body: emitter.output,
        rejected: emitter.rejected,
    })
}

// Add the functions a module imports with `from ... import` to its own.
fn imported_functions(
    program: &Program,
    index: usize,
    shared: &Shared,
) -> HashMap<String, Signature> {
    let mut functions = shared.signatures[index].clone();
    let module = &program.modules[index];
    for stmt in module.parsed.suite() {
        let Stmt::ImportFrom(import) = stmt else {
            continue;
        };
        for alias in &import.names {
            let name = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
            let Some((source, def)) = program.function(index, name) else {
                continue;
            };
            if source == index {
                continue;
            }
            if let Some(signature) = shared.signatures[source].get(def.name.as_str()) {
                let id = format!("crate::m{source}::{}", signature.id);
                functions.insert(
                    name.to_owned(),
                    Signature {
                        id,
                        ..signature.clone()
                    },
                );
            }
        }
    }
    functions
}

// Declare the module state a module's items read and write.
fn declare_globals(shared: &Shared, index: usize, body: String) -> String {
    let mut globals = shared
        .globals
        .iter()
        .filter(|((module, _), _)| *module == index)
        .map(|((_, name), (slot, ty))| (*slot, name, *ty))
        .collect::<Vec<_>>();
    if globals.is_empty() {
        return body;
    }
    globals.sort_by_key(|(slot, _, _)| *slot);
    let visibility = if index == 0 { "" } else { "pub(crate) " };
    let mut text = String::from("thread_local! {\n");
    for (slot, name, ty) in globals {
        writeln!(
            text,
            "    {visibility}static G{slot}: rt::Global<{ty}> = const {{ rt::Global::new() }}; // {name}"
        )
        .expect("writing to a String cannot fail");
    }
    text.push_str("}\n\n");
    text.push_str(&body);
    text
}

// Import the runtime items a module's code names.
fn runtime_imports(code: &str) -> String {
    let used = identifiers(code);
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
    format!("use ferropy_runtime::{{{}}};\n\n", imports.join(", "))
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

struct Emitter<'a, 'db> {
    program: &'a Program<'db>,
    // The module being emitted, as an index into the program's modules.
    module: usize,
    model: SemanticModel<'db>,
    shared: &'a mut Shared,
    // The first constant site of this module.
    site: u32,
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

impl<'a, 'db> Emitter<'a, 'db> {
    fn new(
        program: &'a Program<'db>,
        module: usize,
        shared: &'a mut Shared,
        functions: HashMap<String, Signature>,
        site: u32,
    ) -> Self {
        let model = &program.modules[module].model;
        Self {
            program,
            module,
            model: SemanticModel::new(model.db(), model.program_file()),
            shared,
            site,
            functions,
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
        }
    }
}

impl Emitter<'_, '_> {
    fn location(&self, offset: TextSize) -> String {
        let position = diagnostics::position(self.model.db(), self.model.file(), offset);
        format!("{}:{position}", self.program.modules[self.module].path)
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
