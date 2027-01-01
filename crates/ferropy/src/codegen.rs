//! Emit a Rust program linked with ferropy-runtime from ty's typed syntax tree.

mod arguments;
mod asyncio;
mod attributes;
mod builtin_methods;
mod bytes;
pub(crate) mod c_abi;
mod call_free;
mod callables;
mod calls;
mod captures;
mod class_hooks;
mod class_values;
mod classes;
mod collections;
mod comparisons;
mod comprehensions;
mod containers;
mod conversions;
mod coroutines;
mod dataclasses;
mod declarations;
mod decorators;
mod defaults;
mod dispatch;
mod enums;
mod exceptions;
mod expr;
mod finals;
mod fstring;
mod functions;
mod generators;
mod imports;
mod invocation;
mod items;
mod iterables;
mod iteration;
mod lazy;
mod library;
mod loops;
mod module;
mod operands;
mod operators;
mod ordering;
mod patterns;
mod projection;
mod protocols;
mod recovery;
mod scope;
mod sequence;
mod sets;
mod state;
mod stdlib;
mod stmt;
mod stored;
mod strings;
mod unpacking;
mod unwind;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    error::Error,
    fmt,
    path::PathBuf,
    rc::Rc,
    slice,
};

use anyhow::{Context, Result, anyhow, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_db::{
    files::File,
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{PythonVersion, Stmt};
use ruff_python_stdlib::identifiers;
use ruff_text_size::{Ranged, TextRange};

use self::module::{declare_globals, emit_module, identifiers, reads_functions, runtime_imports};
use self::state::{Emitter, Shared, Signature};
use crate::analysis::{classes::Classes, dunder::Dunder, ownership::Operations};
use crate::db::TranspilerDb;
use crate::diagnostics::{OutputFormat, Rejection, Report};
use crate::hir::decl::HirProgram;
use crate::hir::resolve::ModuleName;
use crate::program::{self, Module, Program, Root};
use crate::python_version::Environment;
use crate::{Release, analysis, cpython, marker, syntax, third_party, units, validation};

/// The kind of crate to generate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Crate {
    /// A program whose `main` runs the entry module as `__main__`.
    #[default]
    Binary,
    /// A library that Rust code calls as Python code imports the module.
    ///
    /// The entry module is named after its file, so `__main__` blocks do not
    /// run. The root exports the top-level functions that a literal
    /// `__all__` lists, or without one each function not starting with `_`,
    /// plus `__import__`. Each export runs the module's code first, once.
    /// Module state belongs to the first calling thread. Other threads get a
    /// `RuntimeError`, even after that thread exits. Import cycles are
    /// rejected, because a library resets a module whose code raised.
    Library,
    /// A library whose module also has C ABI functions that read the exports'
    /// defaults. It is a [`Crate::Library`] in every other respect.
    CLibrary,
}

impl Crate {
    /// Report whether this is a library, which Rust or C code calls.
    pub(crate) fn is_library(self) -> bool {
        matches!(self, Self::Library | Self::CLibrary)
    }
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
/// [`Rejection`], rendered in `format`, if ty
/// reports a diagnostic or any module uses unsupported syntax or types. One
/// rejection covers every module.
pub fn emit_rust(
    path: &SystemPath,
    python: Option<Release>,
    format: OutputFormat,
    kind: Crate,
) -> Result<String> {
    let (db, file) = analysis::open(
        path,
        python.map(|release| release.version),
        analysis::Purpose::Emit,
    )?;
    let name = match kind {
        Crate::Binary => "__main__",
        Crate::Library | Crate::CLibrary => {
            // Code imports a module by its name. `__main__` and `__init__`
            // name a script and a package, not an importable module.
            let name = path.file_stem().unwrap_or_default();
            if !identifiers::is_identifier(name) || matches!(name, "__main__" | "__init__") {
                bail!("a library is named after its module, and `{name}` is not a module name");
            }
            name
        }
    };
    let runtime_root = match kind {
        Crate::Binary => Some(
            file.path(&db)
                .as_system_path()
                .context("the entry file is not on disk")?
                .parent()
                .context("the entry file has no directory")?,
        ),
        Crate::Library | Crate::CLibrary => None,
    };
    let program = Program::load(&db, file, path, name, runtime_root);
    emit_program(&program, &db, path, format, kind, python)
}

pub(crate) fn emit_program(
    program: &Program,
    db: &TranspilerDb,
    path: &SystemPath,
    format: OutputFormat,
    kind: Crate,
    python: Option<Release>,
) -> Result<String> {
    let file = program.modules[0].model.file();
    match check(program, db, kind)? {
        Checked::Accepted(code, _) => {
            pretty(code).context("internal error: the emitter produced invalid Rust")
        }
        Checked::Rejected(mut report, silenced, _) => {
            if let Some(silenced) = silenced {
                match kind {
                    Crate::Binary => {
                        let version = db.program().python_version(db);
                        let entry = file
                            .path(db)
                            .as_system_path()
                            .context("entry is not on disk")?;
                        // Only the notes on a fallback build need the environment.
                        if let Ok(free_threaded) = free_threaded(python, entry, version) {
                            let target = Release {
                                version,
                                free_threaded,
                            };
                            let root = entry.parent().context("entry has no directory")?;
                            let plan = cpython::Plan::new(program, &report, root, target)?;
                            plan.report(&mut report);
                            report.extend(plan.unmet());
                        }
                    }
                    Crate::Library | Crate::CLibrary => {
                        units::report_strict(program, &mut report, &silenced);
                    }
                }
            }
            Err(report.render(db, file, path, format).into())
        }
        Checked::Endless(mut report) => {
            let entry = file.path(db).as_system_path();
            if let (Crate::Binary, Some(entry)) = (kind, entry) {
                let version = db.program().python_version(db);
                if let Ok(free_threaded) = free_threaded(python, entry, version) {
                    report.extend(endless(
                        program,
                        Release {
                            version,
                            free_threaded,
                        },
                    ));
                }
            }
            Err(report.render(db, file, path, format).into())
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

enum Checked<'a> {
    /// The code of a program both accept.
    Accepted(TokenStream, Box<HirProgram<'a>>),
    /// A rejected program's errors, with the ranges where the emitter failed
    /// without one. The ranges are `None` when a module does not parse,
    /// because parser recovery nodes have no meaning to emit.
    Rejected(
        Report,
        Option<Vec<(usize, TextRange)>>,
        Option<Box<HirProgram<'a>>>,
    ),
    /// The errors of a program whose types nothing can read, because following
    /// one of its type aliases never ends.
    Endless(Report),
}

fn check<'a>(program: &'a Program<'_>, db: &TranspilerDb, kind: Crate) -> Result<Checked<'a>> {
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
    if let Err(report) = validation::precheck(program) {
        return Ok(Checked::Endless(report));
    }
    let classes = Classes::collect(program);
    let Err(mut report) = validation::validate(program, db, &classes, kind) else {
        // Emitter rejections report like the gate's. Any other emitter error
        // means the gate missed a construct. ty's warnings show with them.
        let mut report = Report::from_ty_all(program.modules.iter().map(|module| &module.model));
        let hir = HirProgram::lower(program, &classes, kind.is_library());
        let gated = vec![Vec::new(); program.modules.len()];
        let Emission { code, rejected, .. } = emit(program, &classes, &hir, db, gated, kind)
            .context(
                "internal error: the strict gate accepted a program that the emitter rejects",
            )?;
        if rejected.is_empty() {
            return Ok(Checked::Accepted(code, Box::new(hir)));
        }
        add(&mut report, rejected);
        return Ok(Checked::Rejected(
            report,
            Some(Vec::new()),
            Some(Box::new(hir)),
        ));
    };
    // Emission skips the statements ty or the gate already rejected.
    if program
        .modules
        .iter()
        .any(|module| !module.parsed.has_valid_syntax())
    {
        return Ok(Checked::Rejected(report, None, None));
    }
    let hir = HirProgram::lower(program, &classes, kind.is_library());
    let gated = program
        .modules
        .iter()
        .map(|module| report.ranges(module.model.file()).collect())
        .collect();
    let Emission {
        rejected, silenced, ..
    } = emit(program, &classes, &hir, db, gated, kind)
        .context("internal error: the emitter failed outside the code the gate rejected")?;
    add(&mut report, rejected);
    Ok(Checked::Rejected(
        report,
        Some(silenced),
        Some(Box::new(hir)),
    ))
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
    /// The top-level names of the standard library modules it imports, itself
    /// or through installed distributions.
    pub(crate) standard_library: BTreeSet<String>,
    pub(crate) embedded: Vec<(&'static str, &'static str)>,
    /// The native code that runs part of the program, if any does.
    pub(crate) native: Option<cpython::Mixed>,
    /// How many units the program has.
    pub(crate) units: usize,
    /// How many functions the native marker marks.
    pub(crate) marked: usize,
    /// What the files may lack, as messages.
    pub(crate) warnings: Vec<String>,
}

/// A program that the strict gate rejects, as a fallback build loads it.
pub(crate) struct Request<'a> {
    /// The entry file.
    pub(crate) path: &'a SystemPath,
    pub(crate) python: Option<Release>,
    pub(crate) format: OutputFormat,
    /// Top-level packages the program cannot have, which its modules must
    /// not import.
    pub(crate) missing: &'a [&'a str],
    /// Modules the program runs besides those it imports.
    pub(crate) include: &'a [String],
    /// Describes the interpreter that runs the program on the release it
    /// follows, which only extension modules need.
    pub(crate) target: &'a dyn Fn(Release) -> Result<third_party::Target>,
    /// Describes the standard library of that release for explicit includes.
    pub(crate) stdlib: &'a dyn Fn(Release) -> Result<third_party::StandardLibrary>,
    pub(crate) decode: &'a dyn Fn(Release, &SystemPath) -> Result<Option<String>>,
}

/// Find the modules the program imports from its own directory and from
/// installed distributions, with the included modules and those they import,
/// checking local modules for valid syntax. With `native`, which reports
/// whether the release compiles each module's source, the functions the
/// native emitter can emit run natively, except on a free-threaded build.
///
/// # Errors
///
/// Returns a [`Rejection`] if a module imports a
/// missing package or a distribution the archive cannot serve, if a local
/// module has invalid syntax, or if an include names such a module or none.
/// Returns an error if the file cannot be opened, the release cannot be resolved,
/// an include is not a module name, the Python environment cannot be read
/// or uses a free-threaded build that ferropy cannot run, and the errors of
/// the request's functions or `native`.
pub(crate) fn sources(request: &Request, native: Option<&Compiles>) -> Result<Sources> {
    load(request, |db, program, mut sources| {
        sources.marked = marker::count(program);
        // Every backend rejects a misplaced marker.
        let mut misplaced = Report::default();
        marker::report_misplaced(program, &mut misplaced);
        fail(db, program, request, misplaced)?;
        if let Some(compiles) = native {
            sources.native = mixed(db, program, request, &sources, compiles)?;
        }
        Ok(sources)
    })
}

/// Report why the strict gate rejects the program that a fallback build
/// compiles, and which parts of it the build runs from source.
///
/// # Errors
///
/// Returns the errors of [`sources`], or an error if the gate accepts the
/// program.
pub(crate) fn explain(request: &Request, compiles: &Compiles) -> Result<Rejection> {
    load(request, |db, program, sources| {
        let report = match check(program, db, Crate::Binary)? {
            Checked::Accepted(..) => {
                bail!(
                    "internal error: the strict gate accepts the program with its included modules"
                )
            }
            Checked::Rejected(mut report, silenced, _) => {
                if silenced.is_some() {
                    let (plan, _) =
                        plan(program, &report, &sources.root, sources.python, compiles)?;
                    plan.report(&mut report);
                    report.extend(plan.unmet());
                }
                report
            }
            Checked::Endless(mut report) => {
                report.extend(endless(program, sources.python));
                report
            }
        };
        let file = program.modules[0].model.file();
        Ok(report.render(db, file, request.path, request.format))
    })
}

// Load the program that a fallback build compiles and pass it to `finish`
// with its files, which name no native code yet.
fn load<T>(
    request: &Request,
    finish: impl FnOnce(&TranspilerDb, &Program, Sources) -> Result<T>,
) -> Result<T> {
    let &Request {
        path,
        python,
        format,
        missing,
        include,
        target,
        stdlib,
        decode,
    } = request;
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
    let (programs, outright) = programs(&db, file, path, &root, &include)?;
    let mut report = Report::default();
    let mut syntax = Report::default();
    let mut modules = vec![entry];
    let mut own = Vec::new();
    let mut loaded = HashSet::new();
    let all = programs
        .iter()
        .flat_map(|program| &program.modules)
        .enumerate()
        .map(|(index, module)| (module, index >= outright));
    for (module, doctest) in all {
        let Some(module_path) = module.model.file().path(&db).as_system_path() else {
            continue;
        };
        if !module_path.starts_with(&root) || !loaded.insert(module.model.file()) {
            continue;
        }
        if module.model.file() != file {
            modules.push(module_path.to_path_buf());
        }
        own.push((module, doctest));
        // A doctest example that cannot import a module fails alone.
        if doctest {
            continue;
        }
        if let Some(invalid) = Report::invalid_syntax(&module.model) {
            syntax.extend(invalid);
            continue;
        }
        report_missing(module, missing, &mut report);
    }
    if let Err(report) = syntax.check() {
        return Err(report.render(&db, file, path, format).into());
    }
    let release = Release {
        version,
        free_threaded: free_threaded(python, &modules[0], version)?,
    };
    let embedded = marker::embedded(&db, &programs);
    let installed = third_party::installed(
        &db,
        &root,
        &embedded.roots,
        &own,
        runs_doctests(&programs),
        version,
        missing,
        &include,
        &|| target(release),
        &|| stdlib(release),
        &|path| decode(release, path),
        &mut report,
    );
    if let Err(report) = report.check() {
        return Err(report.render(&db, file, path, format).into());
    }
    let installed = installed?;
    let sources = Sources {
        python: release,
        root,
        modules,
        files: installed.files,
        standard_library: installed.standard_library,
        embedded: embedded.files,
        native: None,
        units: units::count(&programs[0]),
        marked: 0,
        warnings: installed.warnings,
    };
    finish(&db, &programs[0], sources)
}

// Report each import of a package in `missing` that runs as `module` runs.
fn report_missing(module: &Module, missing: &[&str], report: &mut Report) {
    for (stmt, _) in program::runtime_imports(module.parsed.suite(), &module.dead) {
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

/// Whether a release compiles the source of each module.
pub(crate) type Compiles<'a> = dyn Fn(Release, &[cpython::Module]) -> Result<Vec<bool>> + 'a;

// The errors of marked functions in a program where following a type alias never
// ends, so that every function runs from source.
fn endless(program: &Program, release: Release) -> Report {
    if cpython::source_only_target(release).is_some() {
        return Report::default();
    }
    cpython::unmet(program, "a recursive type alias whose type arguments grow")
}

// The native code of the program that `request` loads as `sources`, given
// that the strict gate rejects it. Fails if a marked function needs the
// interpreter.
fn mixed(
    db: &TranspilerDb,
    program: &Program,
    request: &Request,
    sources: &Sources,
    compiles: &Compiles,
) -> Result<Option<cpython::Mixed>> {
    if cpython::source_only_target(sources.python).is_some() {
        return Ok(None);
    }
    let report = match check(program, db, Crate::Binary)? {
        Checked::Endless(_) => {
            fail(db, program, request, endless(program, sources.python))?;
            return Ok(None);
        }
        Checked::Accepted(..) | Checked::Rejected(_, None, _) => return Ok(None),
        Checked::Rejected(report, Some(_), _) => report,
    };
    let (plan, mixed) = plan(program, &report, &sources.root, sources.python, compiles)?;
    fail(db, program, request, plan.unmet())?;
    Ok(mixed)
}

// Fail with `errors` if it has any.
fn fail(db: &TranspilerDb, program: &Program, request: &Request, errors: Report) -> Result<()> {
    errors.check().map_err(|errors| {
        let file = program.modules[0].model.file();
        errors.render(db, file, request.path, request.format)
    })?;
    Ok(())
}

/// The placement of a program that only a fallback build accepts, without
/// checking its native markers.
#[cfg(test)]
pub(crate) fn placement(
    db: &TranspilerDb,
    program: &Program,
    root: &SystemPath,
    release: Release,
    compiles: &Compiles,
) -> Result<Option<cpython::Mixed>> {
    let Checked::Rejected(report, Some(_), _) = check(program, db, Crate::Binary)? else {
        return Ok(None);
    };
    Ok(plan(program, &report, root, release, compiles)?.1)
}

// How a fallback build runs a program, given its errors, and its native code.
// Modules that the release cannot compile run from source. `CPython` rejects
// some modules that ty accepts, such as one with too many nested blocks.
// Importing one raises its error, which the program may catch.
fn plan<'a, 'db>(
    program: &'a Program<'db>,
    report: &Report,
    root: &SystemPath,
    release: Release,
    compiles: &Compiles,
) -> Result<(cpython::Plan<'a, 'db>, Option<cpython::Mixed>)> {
    let mut plan = cpython::Plan::new(program, report, root, release)?;
    let mut mixed = plan.emit()?;
    if let Some(first) = &mixed {
        let uncompilable: HashSet<_> = compiles(release, &first.modules)?
            .into_iter()
            .zip(&first.modules)
            .filter(|(compiles, _)| !compiles)
            .map(|(_, module)| module.path.clone())
            .collect();
        if !uncompilable.is_empty() {
            plan.exclude(&uncompilable);
            mixed = plan.emit()?;
        }
    }
    Ok((plan, mixed))
}

// The program the build compiles: the entry file, the modules `include` names
// and, after as many modules as the build runs outright, those that only
// doctest examples import or that `pkgutil` or `__import__` loads. Such a
// module may have invalid syntax, which fails what loads it and not the build,
// so the program skips it. The programs after the first hold every such module.
fn programs<'db>(
    db: &'db TranspilerDb,
    file: File,
    path: &SystemPath,
    root: &SystemPath,
    include: &[ModuleName],
) -> Result<(Vec<Program<'db>>, usize)> {
    let mut roots = vec![Root {
        file,
        path: path.to_path_buf(),
        name: "__main__".to_owned(),
    }];
    for name in include {
        let mut names: Vec<ModuleName> = name.ancestors().collect();
        names.reverse();
        for name in names {
            if let Some(included) =
                third_party::local(db, root, file, &name).and_then(|module| module.file(db))
            {
                roots.push(local_root(db, included, &name)?);
            }
        }
    }
    let mut programs = vec![Program::load_roots(db, &roots, HashSet::new(), Some(root))];
    let outright = programs[0].modules.len();
    let mut doctests = runs_doctests(&programs);
    let version = db.program().python_version(db);
    let resolver = db.program().resolver_environment(db);
    // The program's own modules that only doctest examples or calls load,
    // which the program runs as it runs included ones.
    let mut loaded: HashSet<File> = programs[0]
        .modules
        .iter()
        .map(|module| module.model.file())
        .collect();
    let mut next = 0;
    while let Some(program) = programs.get(next) {
        let mut found = Vec::new();
        let mut called = Vec::new();
        for module in &program.modules {
            let importing = module.model.file();
            for (_, load) in program::loads(&module.model, resolver, &module.dead) {
                for (name, local) in third_party::local_loads(db, root, importing, &load)? {
                    if loaded.insert(local) {
                        called.push(local_root(db, local, &name)?);
                    }
                }
            }
            if !doctests {
                continue;
            }
            for (stmt, _) in
                program::doctests::imports(module.parsed.suite(), &module.dead, version)
            {
                for name in program::imported_names(db, importing, &stmt) {
                    if let Some(local) = third_party::local(db, root, importing, &name)
                        .and_then(|module| module.file(db))
                        && loaded.insert(local)
                    {
                        found.push(local_root(db, local, &name)?);
                    }
                }
            }
        }
        let found = found.iter().map(slice::from_ref);
        for roots in found.chain((!called.is_empty()).then_some(&called[..])) {
            let program = Program::load_roots(db, roots, HashSet::new(), Some(root));
            loaded.extend(program.modules.iter().map(|module| module.model.file()));
            programs.push(program);
        }
        next += 1;
        // A module that only a call loads may be the first to import `doctest`,
        // which runs the examples of those before it too.
        if !doctests && runs_doctests(&programs[next..]) {
            doctests = true;
            next = 0;
        }
    }
    if programs.len() == 1 {
        return Ok((programs, outright));
    }
    let mut skipped = HashSet::new();
    for module in programs[1..].iter().flat_map(|program| &program.modules) {
        let file = module.model.file();
        if programs[0].module_index(file).is_some() {
            continue;
        }
        if module.parsed.has_valid_syntax() {
            // A skipped module may be all that imports this one.
            roots.push(Root {
                file,
                path: module.path.clone(),
                name: module.name.clone(),
            });
        } else {
            skipped.insert(file);
        }
    }
    programs[0] = Program::load_roots(db, &roots, skipped, Some(root));
    Ok((programs, outright))
}

fn local_root(db: &TranspilerDb, file: File, name: &ModuleName) -> Result<Root> {
    let path = file
        .path(db)
        .as_system_path()
        .with_context(|| format!("the module `{name}` is not on disk"))?
        .to_path_buf();
    Ok(Root {
        file,
        path,
        name: name.to_string(),
    })
}

// Whether a module of `programs` imports `doctest`, which runs the examples
// in docstrings.
fn runs_doctests(programs: &[Program]) -> bool {
    programs
        .iter()
        .flat_map(|program| &program.modules)
        .any(|module| program::doctests::runs(module.parsed.suite(), &module.dead))
}

// Whether the program runs on the free-threaded build of `version`. A release
// given without a `t` asks for the default build. Without one, the Python
// environment of the `entry` file decides, but an environment of another
// release says nothing about this one's build. An environment on a
// free-threaded build ferropy cannot run is an error, since its packages'
// extensions would not load on the default build.
pub(crate) fn free_threaded(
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
    fn operation(node: &impl Ranged, construct: impl Into<String>) -> anyhow::Error {
        Self::error(node, "unsupported-operation", construct, false)
    }

    fn planned(node: &impl Ranged, construct: impl Into<String>) -> anyhow::Error {
        Self::error(node, "unsupported-operation", construct, true)
    }

    // Reading a name that some path does not bind.
    fn unbound(node: &impl Ranged, construct: impl Into<String>) -> anyhow::Error {
        Self::error(node, "possibly-unbound", construct, false)
    }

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

/// A value or call that does not fit the type or function it is used with.
/// ty rules this out, except in a method that a class inherits.
#[derive(Debug)]
struct Mismatch(String);

impl Mismatch {
    fn error(message: String) -> anyhow::Error {
        anyhow::Error::new(Self(message))
    }
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for Mismatch {}

struct Emission {
    code: TokenStream,
    rejected: Vec<(usize, Unsupported)>,
    silenced: Vec<(usize, TextRange)>,
}

fn pretty(code: TokenStream) -> Result<String> {
    let code = Operations::render(code)?;
    let file = syn::parse2::<syn::File>(code)?;
    Ok(prettyplease::unparse(&file))
}

// Declare the release whose behavior the program follows.
fn release(db: &TranspilerDb) -> TokenStream {
    let (major, minor) = db.program().python_version(db).as_tuple();
    let release = format_ident!("V{major}_{minor}");
    quote!(const PYTHON: rt::Python = rt::Python::#release;)
}

fn emit<'db>(
    program: &Program<'db>,
    classes: &Classes<'_, 'db>,
    hir: &HirProgram,
    db: &TranspilerDb,
    gated: Vec<Vec<TextRange>>,
    kind: Crate,
) -> Result<Emission> {
    let mut shared = Shared::new(program, classes, gated, kind);
    for index in 0..hir.modules.len() {
        let mut emitter = Emitter::new(program, index, classes, &mut shared, HashMap::new());
        let hir_module = &hir.modules[index];
        if !hir_module.cyclic {
            emitter.find_constants(hir_module);
        }
        emitter.declare_all(hir, index)?;
        let functions = Rc::unwrap_or_clone(emitter.functions);
        Rc::make_mut(&mut shared.signatures).push(functions);
    }
    // Re-emit after widening storage or signatures, or demoting constants.
    // Each transition moves up a finite lattice, so retries terminate.
    let emitted = loop {
        shared.retry = false;
        shared.unshared = Rc::default();
        let mut emitted = Vec::new();
        for index in 0..hir.modules.len() {
            emitted.push(emit_module(program, index, classes, hir, &mut shared)?);
        }
        // A function that code reads from a value can stand for an object.
        if shared.called.is_empty() && emitted.iter().any(|module| reads_functions(&module.items)) {
            let callable = (0..classes.entries.len())
                .filter(|&class| classes.defined(class, Dunder::Call).is_some());
            shared.called.extend(callable);
            shared.retry |= !shared.called.is_empty();
        }
        if !shared.retry {
            break emitted;
        }
    };
    let mut rejected = Vec::new();
    // A function whose signature the gate rejected, as it rejects a
    // `*args` parameter, failed with an error; its body is still checked.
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
    let python = uses_python.then(|| release(db));
    let library = kind.is_library();
    let mut code = classes::define(program, classes, hir, &shared)?;
    if library {
        code.extend(library::root(program, db, hir, &shared.signatures[0]));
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
