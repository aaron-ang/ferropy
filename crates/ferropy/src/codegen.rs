//! Emit a Rust program linked with ferropy-runtime from ty's typed syntax tree.

mod expr;
mod finals;
mod fstring;
mod functions;
mod imports;
mod library;
mod loops;
mod scope;
mod stmt;

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt, mem,
    path::PathBuf,
};

use anyhow::{Context, Result, anyhow, bail};
use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use quote::{format_ident, quote};
use ruff_db::{
    files::File,
    source,
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{Expr, PythonVersion, Stmt};
use ruff_python_stdlib::identifiers;
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_module_resolver::ModuleName;
use ty_python_semantic::{HasType, SemanticModel};

use self::expr::Typed;
use self::scope::Local;
use crate::db::TranspilerDb;
use crate::diagnostics::{self, OutputFormat, Report};
use crate::program::{self, Program};
use crate::python_version::Environment;
use crate::rust_type::{self, RustType};
use crate::{Release, analysis, cpython, syntax, third_party, units, validation};

/// The kind of crate to generate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Crate {
    /// A program whose `main` runs the entry module as `__main__`.
    #[default]
    Binary,
    /// A library that Rust code calls as Python code imports the module.
    ///
    /// The entry module is named after its file, so `__main__` blocks do not
    /// run. The root exports each top-level function not starting with `_`,
    /// plus `__import__`. Each export runs the module's code first, once.
    /// Module state belongs to the first calling thread. Other threads get a
    /// `RuntimeError`, even after that thread exits. Import cycles are
    /// rejected, because a library resets a module whose code raised.
    Library,
}

/// Generate a Rust crate linked with ferropy-runtime for a typed Python
/// program, given its entry file.
///
/// The crate holds every first-party module the entry file imports, each an
/// inline `mod` block, so the output is one Rust file. A binary's entry
/// module is the crate root instead.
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
    kind: Crate,
) -> Result<String> {
    let (db, file) = analysis::open(path, python, analysis::Purpose::Emit)?;
    let name = match kind {
        Crate::Binary => "__main__",
        Crate::Library => {
            // Code imports a module by its name. `__main__` and `__init__`
            // name a script and a package, not an importable module.
            let name = path.file_stem().unwrap_or_default();
            if !identifiers::is_identifier(name) || matches!(name, "__main__" | "__init__") {
                bail!("a library is named after its module, and `{name}` is not a module name");
            }
            name
        }
    };
    let program = Program::load(&db, file, path, name, None);
    match check(&program, &db, kind)? {
        Checked::Accepted(code) => {
            pretty(code).context("internal error: the emitter produced invalid Rust")
        }
        Checked::Rejected(mut report, silenced) => {
            if let Some(silenced) = silenced {
                units::report(&program, &mut report, &silenced);
            }
            Err(report.render(&db, file, path, format).into())
        }
    }
}

/// Count the units of a program, given its entry file: one for each
/// top-level function and one for each module's other top-level statements,
/// across every first-party module the entry file imports. A fallback build
/// runs each unit natively or from source.
///
/// The program follows `python` when given. Otherwise ferropy infers the
/// release as [`emit_rust`] does.
///
/// # Errors
///
/// Returns an error if the file cannot be loaded or the Python release cannot
/// be resolved or is unsupported.
pub fn count_units(path: &SystemPath, python: Option<PythonVersion>) -> Result<usize> {
    let (db, file) = analysis::open(path, python, analysis::Purpose::Emit)?;
    // Load from the entry's directory as a fallback build does, so local
    // files that shadow vendored stubs count too.
    let entry = file
        .path(&db)
        .as_system_path()
        .context("the entry file is not on disk")?;
    let root = entry.parent().context("the entry file has no directory")?;
    let program = Program::load(&db, file, entry, "__main__", Some(root));
    Ok(units::count(&program))
}

/// What the strict gate and the emitter make of a program.
enum Checked {
    /// The code of a program both accept.
    Accepted(TokenStream),
    /// A rejected program's errors, with the ranges where the emitter failed
    /// without one. The ranges are `None` when a module does not parse,
    /// because parser recovery nodes have no meaning to emit.
    Rejected(Report, Option<Vec<(usize, TextRange)>>),
}

// Check a program with the strict gate, then emit it, so one run reports
// the emitter's rejections with the gate's.
fn check(program: &Program, db: &TranspilerDb, kind: Crate) -> Result<Checked> {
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
    let Err(mut report) = validation::validate(program, kind) else {
        // Emitter rejections report like the gate's. Any other emitter error
        // means the gate missed a construct. ty's warnings show with them.
        let mut report = Report::from_ty_all(program.modules.iter().map(|module| &module.model));
        let gated = vec![Vec::new(); program.modules.len()];
        let Emission { code, rejected, .. } = emit(program, db, gated, kind).context(
            "internal error: the strict gate accepted a program that the emitter rejects",
        )?;
        if rejected.is_empty() {
            return Ok(Checked::Accepted(code));
        }
        add(&mut report, rejected);
        return Ok(Checked::Rejected(report, Some(Vec::new())));
    };
    // Emission skips the statements ty or the gate already rejected.
    if program
        .modules
        .iter()
        .any(|module| !module.parsed.has_valid_syntax())
    {
        return Ok(Checked::Rejected(report, None));
    }
    let gated = program
        .modules
        .iter()
        .map(|module| report.ranges(module.model.file()).collect())
        .collect();
    let Emission {
        rejected, silenced, ..
    } = emit(program, db, gated, kind)
        .context("internal error: the emitter failed outside the code the gate rejected")?;
    add(&mut report, rejected);
    Ok(Checked::Rejected(report, Some(silenced)))
}

/// The Python files a program runs and the release it targets, for a
/// program the strict gate rejects.
#[derive(Debug)]
pub struct Sources {
    /// The release the program follows, resolved as [`emit_rust`] does. It
    /// runs on the free-threaded build if the release given asks for it or,
    /// without one, if the program's Python environment is the
    /// free-threaded build of that release.
    pub python: Release,
    /// The directory imports resolve from: the entry file's directory.
    pub root: SystemPathBuf,
    /// The entry file, then each module under `root` that it imports.
    pub modules: Vec<SystemPathBuf>,
    /// Files of installed distributions with their archive names. A name
    /// ending in a slash is a directory.
    pub files: Vec<(PathBuf, String)>,
    /// The native code that runs part of the program, if any does.
    pub(crate) native: Option<cpython::Mixed>,
    /// How many units the program has.
    pub(crate) units: usize,
}

/// Find the modules the program at `path` imports from its own directory
/// and from installed distributions, with the modules `include` names and
/// those they import, without checking them. `missing` names top-level
/// packages the program cannot have, which its modules must not import.
/// `target` describes the interpreter that runs the program on the release
/// it follows, which only extension modules need. `stdlib` describes the
/// standard library of that release for explicit includes. With `native`,
/// the functions the native emitter can emit run natively, except on a
/// free-threaded build.
///
/// # Errors
///
/// Returns a [`Rejection`](diagnostics::Rejection) if a module imports a
/// package in `missing` or a distribution the archive cannot serve, or if
/// `include` names such a module or none. Returns an error if the file
/// cannot be opened, the release cannot be resolved, a name in `include` is
/// not a module name, the Python environment cannot be read or uses a
/// free-threaded build that ferropy cannot run, and the errors of `target`
/// or `stdlib`.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is an independent input of the build"
)]
pub(crate) fn sources(
    path: &SystemPath,
    python: Option<Release>,
    format: OutputFormat,
    missing: &[&str],
    include: &[String],
    target: &dyn Fn(Release) -> Result<third_party::Target>,
    stdlib: &dyn Fn(Release) -> Result<third_party::StandardLibrary>,
    native: bool,
) -> Result<Sources> {
    let requested = python.map(|release| release.version);
    let (db, file) = analysis::open(path, requested, analysis::Purpose::Emit)?;
    let version = db.program().python_version(&db);
    let entry = file
        .path(&db)
        .as_system_path()
        .context("the entry file is not on disk")?
        .to_path_buf();
    let root = entry
        .parent()
        .context("the entry file has no directory")?
        .to_path_buf();
    let include = include
        .iter()
        .map(|name| ModuleName::new(name).with_context(|| format!("`{name}` is not a module name")))
        .collect::<Result<Vec<_>>>()?;
    let programs = programs(&db, file, path, &root, &include)?;
    let mut report = Report::default();
    let mut modules = vec![entry];
    let mut own = Vec::new();
    let mut loaded = HashSet::new();
    for module in programs.iter().flat_map(|program| &program.modules) {
        let Some(module_path) = module.model.file().path(&db).as_system_path() else {
            continue;
        };
        if !module_path.starts_with(&root) || !loaded.insert(module.model.file()) {
            continue;
        }
        if module.model.file() != file {
            modules.push(module_path.to_path_buf());
        }
        own.push((module.model.file(), &module.parsed.suite()[..]));
        for stmt in program::import_statements(module.parsed.suite(), program::Reach::Runtime) {
            let names: Vec<(&str, TextRange)> = match stmt {
                Stmt::Import(import) => import
                    .names
                    .iter()
                    .map(|alias| (alias.name.as_str(), alias.range()))
                    .collect(),
                Stmt::ImportFrom(import) if import.level == 0 => import
                    .module
                    .iter()
                    .map(|name| (name.as_str(), name.range()))
                    .collect(),
                _ => Vec::new(),
            };
            for (name, range) in names {
                let package = name.split('.').next().unwrap_or(name);
                if missing.contains(&package) {
                    let construct = format!(
                        "importing `{package}` in a program that runs in the embedded interpreter"
                    );
                    report.add(
                        module.model.file(),
                        range,
                        "unsupported-syntax",
                        syntax::Unsupported::new(construct, false).message(),
                    );
                }
            }
        }
    }
    let release = Release {
        version,
        free_threaded: free_threaded(python, &modules[0], version)?,
    };
    let files = third_party::installed(
        &db,
        &root,
        &own,
        version,
        missing,
        &include,
        &|| target(release),
        &|| stdlib(release),
        &mut report,
    );
    if let Err(report) = report.check() {
        return Err(report.render(&db, file, path, format).into());
    }
    let files = files?;
    let native = if native && !release.free_threaded {
        mixed(&db, &programs[0], &root, version)?
    } else {
        None
    };
    let units = units::count(&programs[0]);
    Ok(Sources {
        python: release,
        root,
        modules,
        files,
        native,
        units,
    })
}

/// The native code of the program loaded from `root`, given that the strict
/// gate rejects it.
pub(crate) fn mixed(
    db: &TranspilerDb,
    program: &Program,
    root: &SystemPath,
    version: PythonVersion,
) -> Result<Option<cpython::Mixed>> {
    let Checked::Rejected(report, Some(silenced)) = check(program, db, Crate::Binary)? else {
        return Ok(None);
    };
    let files: Vec<Vec<String>> = program
        .modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            let relative = module
                .model
                .file()
                .path(db)
                .as_system_path()
                .and_then(|path| path.strip_prefix(root).ok())
                .map(|path| path.as_str().replace('\\', "/"));
            match relative {
                None => Vec::new(),
                Some(relative) if index == 0 && relative != "__main__.py" => {
                    vec!["__main__.py".to_owned(), relative]
                }
                Some(relative) => vec![relative],
            }
        })
        .collect();
    cpython::emit(program, &report, &silenced, &files, version)
}

// The program, then each module of its own that `include` names and the
// packages above it, which an import initializes first, loaded with the
// modules they import in turn.
fn programs<'db>(
    db: &'db TranspilerDb,
    file: File,
    path: &SystemPath,
    root: &SystemPath,
    include: &[ModuleName],
) -> Result<Vec<Program<'db>>> {
    let mut programs = vec![Program::load(db, file, path, "__main__", Some(root))];
    for name in include {
        let mut names: Vec<ModuleName> = name.ancestors().collect();
        names.reverse();
        for name in names {
            if let Some(included) =
                third_party::local(db, root, file, &name).and_then(|module| module.file(db))
            {
                let included_path = included
                    .path(db)
                    .as_system_path()
                    .context("an included module is not on disk")?
                    .to_path_buf();
                programs.push(Program::load(
                    db,
                    included,
                    &included_path,
                    name.as_str(),
                    Some(root),
                ));
            }
        }
    }
    Ok(programs)
}

// Whether the program runs on the free-threaded build of `version`. A release
// given without a `t` asks for the default build. Without one, the Python
// environment of the `entry` file decides, but an environment of another
// release says nothing about this one's build. An environment on a
// free-threaded build ferropy cannot run is an error, since its packages'
// extensions would not load on the default build.
fn free_threaded(
    python: Option<Release>,
    entry: &SystemPath,
    version: PythonVersion,
) -> Result<bool> {
    if let Some(release) = python {
        return Ok(release.free_threaded);
    }
    let Some(environment) = Environment::discover(entry)?.filter(|environment| {
        environment.free_threaded()
            && environment
                .release()
                .is_some_and(|release| release.version == version)
    }) else {
        return Ok(false);
    };
    Release::free_threaded(version).map_err(|error| {
        anyhow!(
            "{error}, and {} uses its free-threaded build. Pass `--python-version {version}` \
             to run the default build",
            environment.origin()
        )
    })?;
    Ok(true)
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
    // Recorded by `checked`, with a message in the strict gate's form.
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
    signatures: Vec<HashMap<String, Signature>>,
    // Module-level `Final` names emitted as Rust constants.
    constants: HashMap<(usize, String), finals::Constant>,
    // Module-level names kept as module state, with their slot and storage.
    globals: HashMap<(usize, String), (usize, RustType)>,
    slots: HashMap<usize, usize>,
    // Whether a global's storage or a signature widened, which changes code
    // already emitted for other modules.
    retry: bool,
    // Each module's ranges that ty or the strict gate rejected.
    gated: Vec<Vec<TextRange>>,
    // The names of functions that did not declare in a rejected program,
    // by module. Their bodies are only checked.
    undeclared: Vec<(usize, TextRange)>,
    kind: Crate,
}

impl Shared {
    // Whether ty or the strict gate rejected the program.
    fn rejected(&self) -> bool {
        self.gated.iter().any(|ranges| !ranges.is_empty())
    }
}

// A program's code, the emitter's rejections, and the ranges in a rejected
// program where the emitter failed without one.
struct Emission {
    code: TokenStream,
    rejected: Vec<(usize, Unsupported)>,
    silenced: Vec<(usize, TextRange)>,
}

// One module's emitted items, before its imports and globals are declared.
struct Emitted {
    items: TokenStream,
    rejected: Vec<Unsupported>,
    silenced: Vec<TextRange>,
}

fn pretty(code: TokenStream) -> Result<String> {
    let file = syn::parse2::<syn::File>(code)?;
    Ok(prettyplease::unparse(&file))
}

fn emit(
    program: &Program,
    db: &TranspilerDb,
    gated: Vec<Vec<TextRange>>,
    kind: Crate,
) -> Result<Emission> {
    let mut shared = Shared {
        signatures: Vec::new(),
        constants: HashMap::new(),
        globals: HashMap::new(),
        slots: HashMap::new(),
        retry: false,
        gated,
        undeclared: Vec::new(),
        kind,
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
        let suite = analysis::reachable(&emitter.model, program.modules[index].parsed.suite());
        if !program.modules[index].cyclic {
            emitter.find_constants(&suite);
        }
        emitter.declare_all(&suite)?;
        let functions = emitter.functions;
        shared.signatures.push(functions);
    }
    // Widening a global or a function signature, or demoting a constant to module
    // state, changes code emitted for other modules, so emit every module
    // again until none happens. Each pass widens a global up a finite
    // lattice, widens a parameter or return type once, or demotes one of
    // finitely many constants. A library can also request one wide copy per helper.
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
    // A function whose signature the gate rejected, as it rejects a
    // keyword-only parameter, failed with an error; its body is still checked.
    let mut silenced: Vec<_> = shared
        .undeclared
        .iter()
        .filter(|(module, name)| !shared.gated[*module].contains(name))
        .copied()
        .collect();
    let mut bodies = Vec::new();
    for (index, module) in emitted.into_iter().enumerate() {
        rejected.extend(module.rejected.into_iter().map(|r| (index, r)));
        silenced.extend(module.silenced.into_iter().map(|range| (index, range)));
        let constants = finals::declare_constants(&shared, index);
        let globals = declare_globals(&shared, index);
        let items = module.items;
        let body = quote!(#constants #globals #items);
        let used = identifiers(&body);
        bodies.push((body, used));
    }
    let uses_python = bodies.iter().any(|(_, used)| used.contains("PYTHON"));
    // Operations whose results changed between releases read this constant.
    // A library's root holds only public items, so its entry module keeps it.
    let python = uses_python.then(|| {
        let (major, minor) = db.program().python_version(db).as_tuple();
        let release = format_ident!("V{major}_{minor}");
        quote!(const PYTHON: rt::Python = rt::Python::#release;)
    });
    let library = kind == Crate::Library;
    let mut code = TokenStream::new();
    if library {
        code.extend(library::root(program, db, &shared.signatures[0]));
    }
    for (index, (body, used)) in bodies.into_iter().enumerate() {
        let imports = runtime_imports(&used);
        if index == 0 && !library {
            code.extend(quote!(#imports #python #body));
        } else {
            let python = if index == 0 {
                python.as_ref().map(|python| quote!(pub(crate) #python))
            } else if used.contains("PYTHON") {
                let root = if library {
                    quote!(crate::m0)
                } else {
                    quote!(crate)
                };
                Some(quote! { use #root::PYTHON; })
            } else {
                None
            };
            let name = format!(" `{}`", program.modules[index].name);
            let module = format_ident!("m{index}");
            code.extend(quote! {
                #[doc = #name]
                mod #module {
                    #imports
                    #python
                    #body
                }
            });
        }
    }
    Ok(Emission {
        code,
        rejected,
        silenced,
    })
}

fn emit_module(program: &Program, index: usize, shared: &mut Shared, base: u32) -> Result<Emitted> {
    let functions = shared.signatures[index].clone();
    let root = index == 0 && shared.kind == Crate::Binary;
    let library = index == 0 && !root;
    let mut emitter = Emitter::new(program, index, shared, functions, base);
    let suite = analysis::reachable(&emitter.model, program.modules[index].parsed.suite());
    let cyclic = program.modules[index].cyclic;
    if !cyclic {
        emitter.find_early_bindings(&suite);
    }
    let mut items = TokenStream::new();
    for &stmt in &suite {
        if let Stmt::FunctionDef(def) = stmt {
            if emitter
                .shared
                .undeclared
                .contains(&(index, def.name.range()))
            {
                emitter.scope(|scope| scope.check_body(def))?;
            } else {
                items.extend(emitter.scope(|scope| scope.function(def))?);
                if emitter.functions[def.name.as_str()].needs_wide {
                    items.extend(emitter.scope(|scope| scope.wide_function(def))?);
                }
            }
        }
    }
    items.extend(emitter.scope(|scope| {
        let body = scope.capture(|scope| {
            for &stmt in &suite {
                if let Stmt::FunctionDef(def) = stmt {
                    // Calling by Rust path must not expose a function before Python's def.
                    if cyclic {
                        scope.bind_import(def.name.as_str());
                    }
                } else {
                    scope.checked(stmt)?;
                }
            }
            Ok(())
        })?;
        let locals = scope.finish_scope(0);
        Ok(if root {
            quote! {
                fn run() -> rt::Result<()> {
                    #locals
                    #body
                    Ok(())
                }
            }
        } else {
            // Python runs a module's code on first import only. Code that
            // raised reruns on the next import, in an empty namespace.
            quote! {
                thread_local! { pub(crate) static MODULE: rt::Module = const { rt::Module::new() }; }
                pub(crate) fn run() -> rt::Result<()> {
                    if !rt::Module::start(&MODULE) {
                        return Ok(());
                    }
                    let result = body();
                    if result.is_err() {
                        rt::Module::fail(&MODULE);
                        reset();
                    }
                    result
                }
                fn body() -> rt::Result<()> {
                    #locals
                    #body
                    rt::Module::finish(&MODULE);
                    Ok(())
                }
            }
        })
    })?);
    if library {
        items.extend(quote! {
            pub(crate) fn enter() -> rt::Result<()> {
                static OWNER: rt::Owner = rt::Owner::new();
                OWNER.enter()?;
                run()
            }
        });
    }
    if root {
        items.extend(quote! {
            fn main() {
                if let Err(error) = run() {
                    rt::eprintln!("{error}");
                    std::process::exit(1);
                }
            }
        });
    }
    Ok(Emitted {
        items,
        rejected: emitter.rejected,
        silenced: emitter.silenced,
    })
}

// A module whose code runs on import also gets `reset`, which unbinds every
// name.
fn declare_globals(shared: &Shared, index: usize) -> TokenStream {
    let mut globals = shared
        .globals
        .iter()
        .filter(|((module, _), _)| *module == index)
        .map(|((_, name), (slot, ty))| (*slot, name, *ty))
        .collect::<Vec<_>>();
    globals.sort_by_key(|(slot, _, _)| *slot);
    let ids: Vec<_> = globals
        .iter()
        .map(|(slot, _, _)| format_ident!("G{slot}"))
        .collect();
    let visibility = (index != 0).then(|| quote!(pub(crate)));
    let statics = globals.iter().zip(&ids).map(|((_, name, ty), id)| {
        let name = format!(" {name}");
        quote! {
            #[doc = #name]
            #visibility static #id: rt::Global<#ty> = const { rt::Global::new() };
        }
    });
    let statics = (!globals.is_empty()).then(|| quote!(thread_local! { #(#statics)* }));
    let reset = (index != 0 || shared.kind == Crate::Library).then(|| {
        quote! {
            fn reset() {
                #(rt::Global::clear(&#ids);)*
            }
        }
    });
    quote!(#statics #reset)
}

fn runtime_imports(used: &HashSet<String>) -> TokenStream {
    let items = [
        "Complex64",
        "Op",
        "PyDict",
        "PyInt",
        "PyList",
        "PyNumber",
        "PyTuple",
        "Value",
    ]
    .into_iter()
    .filter(|item| used.contains(*item))
    .map(|item| Ident::new(item, Span::call_site()));
    quote!(use ferropy_runtime::{self as rt #(, #items)*};)
}

// String literals are single tokens, so Python text such as "Open" cannot
// add an unused runtime import.
fn identifiers(code: &TokenStream) -> HashSet<String> {
    fn collect(code: TokenStream, found: &mut HashSet<String>) {
        for tree in code {
            match tree {
                TokenTree::Ident(ident) => {
                    found.insert(ident.to_string());
                }
                TokenTree::Group(group) => collect(group.stream(), found),
                TokenTree::Punct(_) | TokenTree::Literal(_) => {}
            }
        }
    }
    let mut found = HashSet::new();
    collect(code.clone(), &mut found);
    found
}

#[derive(Clone)]
struct Signature {
    // The defining module, and the function's Python name there.
    module: usize,
    name: String,
    // End of the last statement before this def that could call a function.
    last_effect: TextSize,
    // The function's Rust name is `f{index}`.
    index: usize,
    params: Vec<RustType>,
    defaults: Vec<Option<Typed>>,
    returns: RustType,
    // A library wrapper or another wide body can call this function with
    // an argument outside the narrow signature.
    needs_wide: bool,
}

impl Signature {
    fn id(&self) -> Ident {
        format_ident!("f{}", self.index)
    }

    // The function's path from module `from`.
    fn path(&self, from: usize, wide: bool) -> TokenStream {
        let id = if wide {
            functions::wide_id(self)
        } else {
            self.id()
        };
        if from == self.module {
            quote!(#id)
        } else {
            let module = format_ident!("m{}", self.module);
            quote!(crate::#module::#id)
        }
    }
}

struct Emitter<'a, 'db> {
    program: &'a Program<'db>,
    // Index into the program's modules.
    module: usize,
    model: SemanticModel<'db>,
    shared: &'a mut Shared,
    // The first constant site of this module.
    site: u32,
    functions: HashMap<String, Signature>,
    returns: Option<RustType>,
    // The function whose signature the scope's parameters follow, while
    // they can still widen.
    function: Option<String>,
    wide_body: bool,
    locals: HashMap<String, Local>,
    widened: HashMap<String, RustType>,
    retry: bool,
    bound: HashSet<String>,
    // The statements emitted so far in the innermost block.
    output: TokenStream,
    loop_depth: usize,
    // Set while emitting a constant expression that `CPython` folds, whose
    // operations create no objects at runtime.
    folding: bool,
    // Statements rejected so far, in the order the emitter reached them.
    rejected: Vec<Unsupported>,
    // Statements in a rejected program that the emitter failed on without a
    // rejection, so their units fall back.
    silenced: Vec<TextRange>,
    // Names that rejected statements assign, until another assignment
    // binds them. Reads of them take ty's type and emit a placeholder.
    poisoned: HashSet<String>,
    // Names that the module binds before it runs any code that could call
    // its functions.
    early: HashSet<String>,
    // The modules that unaliased `import` statements among those imports
    // initialize, by dotted name, keyed by the name they bind, while it
    // stays bound to that package.
    early_modules: HashMap<String, Vec<String>>,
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
            function: None,
            wide_body: false,
            locals: HashMap::new(),
            widened: HashMap::new(),
            retry: false,
            bound: HashSet::new(),
            output: TokenStream::new(),
            loop_depth: 0,
            folding: false,
            rejected: Vec::new(),
            silenced: Vec::new(),
            poisoned: HashSet::new(),
            early: HashSet::new(),
            early_modules: HashMap::new(),
        }
    }
}

impl Emitter<'_, '_> {
    fn location(&self, offset: TextSize) -> String {
        let position = diagnostics::position(self.model.db(), self.model.file(), offset);
        format!("{}:{position}", self.program.modules[self.module].path)
    }

    fn python(&self) -> PythonVersion {
        let db = self.model.db();
        self.model.program_file().program(db).python_version(db)
    }

    fn python_type(&self, expr: &Expr) -> String {
        expr.inferred_type(&self.model).map_or_else(
            || "unknown".to_owned(),
            |ty| {
                ty.display(self.model.db(), &self.model.program_environment())
                    .to_string()
            },
        )
    }

    fn push(&mut self, statement: TokenStream) {
        self.output.extend(statement);
    }

    fn capture(&mut self, emit: impl FnOnce(&mut Self) -> Result<()>) -> Result<TokenStream> {
        let outer = mem::take(&mut self.output);
        let result = emit(self);
        let block = mem::replace(&mut self.output, outer);
        result.map(|()| block)
    }

    fn ty(&self, node: &(impl HasType + Ranged)) -> Result<RustType> {
        let ty = node
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(node.start())))?;
        rust_type::to_rust_type(self.model.db(), &self.model.program_environment(), ty)
            .with_context(|| self.location(node.start()))
    }
}
