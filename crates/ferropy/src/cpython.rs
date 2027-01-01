//! Emit the native code of mixed programs, which works on `CPython`'s own
//! objects.
//!
//! The program's source defines every function, so each is a real Python
//! function. For each top-level function that ty proves and this emitter
//! supports, the crate holds a native body and a vectorcall entry, which
//! the host attaches to the function when Python creates it. Every value is
//! an object, or a native number that the `cpython` crate's operations turn
//! into an object whenever `CPython` would see it, so each operation's
//! result and error are `CPython`'s own. Code that this emitter cannot emit
//! runs from source.

mod callees;
mod calls;
mod collections;
mod comparisons;
mod exceptions;
mod expr;
pub(crate) mod extension;
mod fstring;
mod function;
mod loops;
mod numbers;
mod order;
mod sites;
mod stmt;
mod unpack;
mod values;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    error::Error,
    fmt::{self, Display, Write as _},
};

use anyhow::{Context as _, Result};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_db::{
    files::File,
    source,
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{PythonVersion, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged as _, TextRange, TextSize};

pub(crate) use self::sites::{Candidate, ConstantUse, Operand, Site, Span};
use crate::Release;
use crate::diagnostics::Report;
use crate::marker;
use crate::program::Program;
use crate::units::{self, Mode, Placement};

/// Why the emitter cannot emit a unit.
#[derive(Debug)]
pub(crate) enum Blocked {
    /// ty proves the code, but the emitter does not support the construct
    /// named.
    Proven(TextRange, String),
    /// ty cannot prove the type of the value at the range.
    Dynamic(TextRange),
}

impl Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Proven(_, construct) => write!(f, "{construct} runs from source"),
            Self::Dynamic(_) => f.write_str("a value has no proven type"),
        }
    }
}

impl Error for Blocked {}

/// The native code of a mixed program.
#[derive(Debug)]
pub(crate) struct Mixed {
    /// The program crate's `main.rs`.
    pub(crate) code: String,
    /// How each unit runs, in program order.
    pub(crate) modes: Vec<(String, Mode)>,
    /// The modules that define native functions.
    pub(crate) modules: Vec<Module>,
    /// The definitions whose code the build compiles, so that the crate
    /// reads the code of the one at index `i` from `src/references/i`, and
    /// where its native body's operations are in that code from
    /// `src/sites/i`.
    pub(crate) references: Vec<Reference>,
}

/// A module that defines native functions.
#[derive(Debug)]
pub(crate) struct Module {
    /// The module's file.
    pub(crate) path: SystemPathBuf,
    /// The source that ty checked and the native code follows, which the
    /// build compiles rather than the file, since the file may have changed.
    pub(crate) source: String,
}

/// A definition in a module's body, whose code the watcher compares with
/// the code of each new function.
#[derive(Debug)]
pub(crate) struct Reference {
    /// The index of the module in [`Mixed::modules`].
    pub(crate) module: usize,
    /// The code's `co_qualname`.
    pub(crate) qualname: String,
    /// The code's `co_firstlineno`.
    pub(crate) line: u32,
    /// The native body's operations, which the build finds in the code.
    pub(crate) sites: Vec<Site>,
}

impl Mixed {
    /// How many units run from source, of how many.
    pub(crate) fn run_from_source(&self) -> (usize, usize) {
        let source = self
            .modes
            .iter()
            .filter(|(_, mode)| !matches!(mode, Mode::Native))
            .count();
        (source, self.modes.len())
    }
}

/// How a fallback build for one release runs each unit of a program.
pub(crate) struct Plan<'a, 'db> {
    program: &'a Program<'db>,
    release: Release,
    // Each module's files relative to the program's directory in the archive.
    // The entry module runs as `__main__.py` and imports by its own name too.
    // A module outside the directory has none and runs from source.
    files: Vec<Vec<String>>,
    emitted: Emitted,
    placements: Vec<Placement<'a>>,
}

impl<'a, 'db> Plan<'a, 'db> {
    /// Place each unit of `program`, whose directory is `root`, given its
    /// errors in `report`.
    ///
    /// Only functions run natively for now: every module's top level runs from
    /// source, and the function watcher gives each function its native body
    /// when the top level defines it. 3.11 has no function watchers, so there
    /// nothing would run natively.
    ///
    /// # Errors
    ///
    /// Returns an error if the emitter fails outside the constructs it rejects,
    /// which is a bug in ferropy.
    pub(crate) fn new(
        program: &'a Program<'db>,
        report: &Report,
        root: &SystemPath,
        release: Release,
    ) -> Result<Self> {
        let files: Vec<Vec<String>> = (0..program.modules.len())
            .map(|index| {
                let relative = program
                    .relative_module_path(index, root)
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
        let (emitted, dynamic, blocked) = functions(program)?;
        let mut placements = units::mixed(program, report, &dynamic, &blocked);
        for placement in &mut placements {
            placement.mode = mode(placement, files[placement.module].is_empty(), release);
        }
        Ok(Self {
            program,
            release,
            files,
            emitted,
            placements,
        })
    }

    /// Run the modules whose files are in `uncompilable` from source.
    pub(crate) fn exclude(&mut self, uncompilable: &HashSet<SystemPathBuf>) {
        for placement in &mut self.placements {
            let model = &self.program.modules[placement.module].model;
            let path = model.file().path(model.db()).as_system_path();
            if placement.mode == Mode::Native
                && path.is_some_and(|path| uncompilable.contains(path))
            {
                placement.mode = Mode::Proven(
                    TextRange::default(),
                    "a module that CPython cannot compile".to_owned(),
                );
            }
        }
    }

    /// The program's native code, or `None` when no function runs natively.
    ///
    /// # Errors
    ///
    /// Returns an error if the emitted code is invalid, which is a bug in
    /// ferropy.
    pub(crate) fn emit(&self) -> Result<Option<Mixed>> {
        let program = self.program;
        let modes: Vec<(String, Mode)> = self
            .placements
            .iter()
            .map(|placement| (name(self.program, placement), placement.mode.clone()))
            .collect();
        let mut modules: Vec<Vec<TokenStream>> = vec![Vec::new(); program.modules.len()];
        let mut functions = Vec::new();
        let mut sources: Vec<Module> = Vec::new();
        let mut indices: HashMap<usize, usize> = HashMap::new();
        let mut references = Vec::new();
        let mut globals: Vec<BTreeSet<String>> = vec![BTreeSet::new(); program.modules.len()];
        for (placement, (_, mode)) in self.placements.iter().zip(&modes) {
            let (Some(def), Mode::Native) = (placement.function, mode) else {
                continue;
            };
            let key = (placement.module, def.name.start());
            let (_, code) = self
                .emitted
                .iter()
                .find(|(emitted, _)| *emitted == key)
                .context("internal error: a native unit has no code")?;
            let places = &code.places;
            let count = code.sites.len();
            let sites = format!("sites/{}", references.len());
            modules[placement.module].push(code.body.clone());
            modules[placement.module]
                .push(quote!(static #places: [Site; #count] = include!(#sites);));
            globals[placement.module].extend(code.globals.iter().cloned());
            let module = module_ident(placement.module);
            let entry = &code.entry;
            let qualname = match placement.class {
                Some(class) => format!("{}.{}", class.name, def.name),
                None => def.name.to_string(),
            };
            let module_model = &program.modules[placement.module].model;
            let line = source::line_index(module_model.db(), module_model.file())
                .line_index(first_line(def))
                .get();
            let line = u32::try_from(line).context("internal error: a line number overflows")?;
            let args = def.parameters.posonlyargs.len() + def.parameters.args.len();
            let args =
                u32::try_from(args).context("internal error: a parameter count overflows")?;
            let source_index = source_index(program, placement.module, &mut sources, &mut indices)?;
            let reference = format!("references/{}", references.len());
            references.push(Reference {
                module: source_index,
                qualname: qualname.clone(),
                line,
                sites: code.sites.clone(),
            });
            for file in &self.files[placement.module] {
                functions.push(quote! {
                    ferropy_host::Function {
                        file: #file,
                        qualname: #qualname,
                        line: #line,
                        args: #args,
                        reference: include_bytes!(#reference),
                        entry: #module::#entry,
                    }
                });
            }
        }
        if functions.is_empty() {
            return Ok(None);
        }
        let modules = rust_modules(modules, globals);
        let count = functions.len();
        let imports = runtime_imports();
        let code = quote! {
            #imports

            fn main() -> std::process::ExitCode {
                ferropy_host::main(&FUNCTIONS)
            }

            static FUNCTIONS: [ferropy_host::Function; #count] = [#(#functions),*];

            #(#modules)*
        };
        let file = syn::parse2::<syn::File>(code)
            .context("internal error: the emitter produced invalid Rust")?;
        Ok(Some(Mixed {
            code: prettyplease::unparse(&file),
            modes,
            modules: sources,
            references,
        }))
    }

    /// Add a note to `report` for each unit that runs from source.
    pub(crate) fn report(&self, report: &mut Report) {
        units::report(self.program, report, &self.placements);
    }

    /// An error for each marked function that runs from source, unless every
    /// function does on the release. Validation reports misplaced markers.
    pub(crate) fn unmet(&self) -> Report {
        let mut errors = Report::default();
        if source_only_target(self.release).is_some() {
            return errors;
        }
        for placement in &self.placements {
            let (Some(def), Mode::Proven(_, reason) | Mode::Unproven(_, reason)) =
                (placement.function, &placement.mode)
            else {
                continue;
            };
            if !marker::marked(self.program, placement.module, def) {
                continue;
            }
            let file = self.program.modules[placement.module].model.file();
            add_unmet(&mut errors, file, def, placement.class, reason);
        }
        errors
    }
}

/// An error for each marked function of a program whose functions all run from
/// source for `reason`.
pub(crate) fn unmet(program: &Program, reason: &str) -> Report {
    let mut errors = Report::default();
    for (index, module) in program.modules.iter().enumerate() {
        for (def, class) in units::functions(module.parsed.suite()) {
            if marker::marked(program, index, def) {
                add_unmet(&mut errors, module.model.file(), def, class, reason);
            }
        }
    }
    errors
}

fn add_unmet(
    errors: &mut Report,
    file: File,
    def: &StmtFunctionDef,
    class: Option<&StmtClassDef>,
    reason: impl Display,
) {
    let label = match class {
        Some(class) => format!("{}.{}", class.name, def.name),
        None => def.name.to_string(),
    };
    errors.add(
        file,
        def.name.range(),
        "native-marker",
        format!("`{label}` is marked native but needs the interpreter: {reason}"),
    );
}

// Where the line that `CPython` gives the code of `def` first starts: its
// first decorator's expression, which can be on a later line than its `@`.
fn first_line(def: &StmtFunctionDef) -> TextSize {
    def.decorator_list
        .first()
        .map_or(def.start(), |decorator| decorator.expression.start())
}

fn runtime_imports() -> TokenStream {
    quote! {
        use ferropy_cpython::{
            Float, Flow, Global, Int, Site, classes, dict, entry::{self, Frame}, errors, eval, iter, list, object, supers, unpack,
        };
        use pyo3::{
            Bound, PyAny, PyResult, Python, ffi, intern,
            types::{
                PyAnyMethods as _, PyBool, PyBytes, PyDict, PyDictMethods as _, PyList,
                PySet, PyString, PyTuple,
            },
        };
    }
}

// The index in `sources` of the source of `module`, which is added the first
// time one of its functions runs natively.
fn source_index(
    program: &Program,
    module: usize,
    sources: &mut Vec<Module>,
    indices: &mut HashMap<usize, usize>,
) -> Result<usize> {
    if let Some(&index) = indices.get(&module) {
        return Ok(index);
    }
    let model = &program.modules[module].model;
    let path = model
        .file()
        .path(model.db())
        .as_system_path()
        .context("internal error: a native module is not on disk")?
        .to_path_buf();
    let source = source::source_text(model.db(), model.file()).to_string();
    sources.push(Module { path, source });
    indices.insert(module, sources.len() - 1);
    Ok(sources.len() - 1)
}

/// The code of each top-level function and method of a top-level class, by
/// module and the start of its name, and where functions cannot run
/// natively: the types the emitter cannot prove and the constructs it cannot
/// emit.
type Emitted = Vec<((usize, TextSize), function::Code)>;

type Functions = (
    Emitted,
    Vec<(usize, TextRange)>,
    Vec<(usize, TextRange, String)>,
);

fn functions(program: &Program) -> Result<Functions> {
    let mut emitted = Vec::new();
    let mut dynamic = Vec::new();
    let mut blocked = Vec::new();
    for (index, module) in program.modules.iter().enumerate() {
        let mut names: HashMap<String, usize> = HashMap::new();
        let super_attr = !function::names_super(module.parsed.suite());
        for (def, class) in units::functions(module.parsed.suite()) {
            let earlier = names.entry(function::item_name(def, class)).or_default();
            let result = function::emit(program, index, def, class, *earlier, super_attr);
            *earlier += 1;
            match result {
                Ok(code) => emitted.push(((index, def.name.start()), code)),
                Err(error) => match error.downcast::<Blocked>() {
                    Ok(Blocked::Proven(range, construct)) => {
                        blocked.push((index, range, construct));
                    }
                    Ok(Blocked::Dynamic(range)) => dynamic.push((index, range)),
                    Err(error) => return Err(error),
                },
            }
        }
    }
    Ok((emitted, dynamic, blocked))
}

// A Rust module for each module with native functions, which holds their
// items and the globals they read.
fn rust_modules(
    modules: Vec<Vec<TokenStream>>,
    globals: Vec<BTreeSet<String>>,
) -> impl Iterator<Item = TokenStream> {
    modules
        .into_iter()
        .zip(globals)
        .enumerate()
        .filter_map(|(index, (bodies, globals))| {
            if bodies.is_empty() {
                return None;
            }
            let module = module_ident(index);
            let globals = globals.iter().map(|name| {
                let ident = global_ident(name);
                quote!(static #ident: Global = Global::new(#name);)
            });
            Some(quote! {
                mod #module {
                    use super::*;

                    #(#globals)*

                    #(#bodies)*
                }
            })
        })
}

pub(crate) fn source_only_target(release: Release) -> Option<&'static str> {
    if release.version < PythonVersion::PY312 {
        Some("a function on Python 3.11")
    } else if release.free_threaded {
        Some("a function on free-threaded Python")
    } else {
        None
    }
}

// Each module's top level runs from source for now.
fn mode(placement: &Placement, outside: bool, release: Release) -> Mode {
    match (&placement.mode, placement.function) {
        (Mode::Native, None) => {
            Mode::Proven(TextRange::default(), "a module's top level".to_owned())
        }
        (Mode::Native, Some(_)) if outside => Mode::Proven(
            TextRange::default(),
            "a module outside the program's directory".to_owned(),
        ),
        (Mode::Native, Some(_)) => source_only_target(release).map_or(Mode::Native, |reason| {
            Mode::Proven(TextRange::default(), reason.to_owned())
        }),
        (mode, _) => mode.clone(),
    }
}

fn name(program: &Program, placement: &Placement) -> String {
    let module = &program.modules[placement.module].name;
    match (placement.function, placement.class) {
        (Some(def), Some(class)) => format!("{module}.{}.{}", class.name, def.name),
        (Some(def), None) => format!("{module}.{}", def.name),
        (None, _) => format!("the top level of `{module}`"),
    }
}

fn module_ident(index: usize) -> Ident {
    format_ident!("m{index}")
}

/// The static that caches a global name's lookups in one module.
fn global_ident(name: &str) -> Ident {
    ident("G", name)
}

/// An identifier for a Python name, which keeps it readable when it is
/// ASCII and spells its code points otherwise, after another separator so
/// the two never meet.
fn ident(prefix: &str, name: &str) -> Ident {
    if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        format_ident!("{prefix}_{name}")
    } else {
        let spelled = name.chars().fold(String::new(), |mut spelled, c| {
            let _ = write!(spelled, "_{:x}", u32::from(c));
            spelled
        });
        format_ident!("{prefix}u{spelled}")
    }
}

#[cfg(test)]
mod tests;
