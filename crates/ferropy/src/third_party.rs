//! Find the installed packages a fallback program imports, and the files the
//! archive needs from them.
//!
//! ty resolves each import of the program's modules, and of the installed
//! modules they reach in turn, to the source file the interpreter runs. The
//! archive holds each reached file and the distribution that records it:
//! its other files, such as package data, its `.dist-info` and its
//! licenses.
//!
//! An import in a function of an installed module, or in a module only such
//! imports reach, may need a module the archive cannot serve. The binary
//! then raises `ImportError` if the function runs, even where `CPython`
//! would find the module, since the walk cannot tell whether the program
//! calls it. Libraries import optional dependencies this way. The program's
//! own imports must all be served.

mod archive;
mod disk;
mod record;
mod source;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    ffi::OsStr,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use ruff_db::{
    files::File,
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{PythonVersion, Stmt};
use ruff_python_stdlib::sys;
use ruff_text_size::{Ranged, TextRange};
use ty_module_resolver::{
    Db, FallibleStrategy, ImportingFile, Module, ModuleName, ModuleResolveMode,
    ResolverEnvironment, SearchPath, SearchPathSettings,
};

use self::{archive::Archive, record::Index};
use crate::diagnostics::Report;
use crate::program::{self, Reach};
use crate::python_version::Environment;
use crate::syntax;

const EMBEDDED: &str = "in a program that runs in the embedded interpreter";

/// Find the installed modules that the program in the directory `root`,
/// given as each of its modules with its statements, imports when it runs
/// on Python `python`, with the modules `include` names, and report each
/// import the archive cannot serve that runs as the program starts, such as
/// one of a standard library package in `missing`. Return the files the
/// archive needs, with their archive names; a name ending in a slash is a
/// directory.
///
/// # Errors
///
/// Returns an error if the program's Python environment or an installed
/// file cannot be read.
pub(crate) fn installed(
    db: &dyn Db,
    root: &SystemPath,
    program: &[(File, &[Stmt])],
    python: PythonVersion,
    missing: &[&str],
    include: &[ModuleName],
    report: &mut Report,
) -> Result<Vec<(PathBuf, String)>> {
    let tops: BTreeSet<String> = program
        .iter()
        .filter_map(|(file, _)| {
            let relative = file.path(db).as_system_path()?.strip_prefix(root).ok()?;
            let top = relative.components().next()?.as_str();
            Some(top.trim_end_matches(".py").to_owned())
        })
        .collect();
    let outside =
        |top: &str| !tops.contains(top) && !sys::is_known_standard_library(python.minor, top);
    let entry = program[0]
        .0
        .path(db)
        .as_system_path()
        .context("the entry file is not on disk")?;
    // Without an environment, only the program and the standard library
    // serve imports.
    let environment = Environment::discover(entry)?;
    let sites: Vec<SystemPathBuf> = match &environment {
        Some(environment) => environment.site_packages()?.into_iter().collect(),
        None => Vec::new(),
    };
    let search_paths = SearchPathSettings {
        src_roots: vec![root.to_path_buf()],
        site_packages_paths: sites.clone(),
        ..SearchPathSettings::empty()
    }
    .to_search_paths(db.system(), db.vendored(), &FallibleStrategy)
    .with_context(|| match &environment {
        Some(environment) => format!("cannot read {}", environment.origin()),
        None => format!("cannot read {root}"),
    })?;
    let mut archives = Vec::new();
    for site in &sites {
        archives.extend(archive::listed(site.as_std_path())?);
    }
    let mut search = Search {
        db,
        root,
        resolver: ResolverEnvironment::new(db, python, search_paths),
        minor: python.minor,
        missing,
        program: program.iter().map(|(file, _)| *file).collect(),
        archives,
        origins: Vec::new(),
        queue: VecDeque::new(),
        seen: HashMap::new(),
        reached: Vec::new(),
        namespaces: BTreeSet::new(),
        rejected: Vec::new(),
        unknown: Vec::new(),
    };
    search.run(program, include)?;
    let first = search.reached.iter().map(|(_, _, origin)| *origin).min();
    if let Some(origin) = first
        && let Some(environment) = &environment
        && let Some(release) = environment.release()
        && release.version != python
    {
        search.rejected.push((
            origin,
            format!(
                "{} from {}, which has Python {}, in a program that targets Python {python}",
                search.origins[origin].what(),
                environment.origin(),
                release.version
            ),
        ));
    }
    if search.report(report) || search.reached.is_empty() && search.namespaces.is_empty() {
        return Ok(Vec::new());
    }
    let roots = sites
        .iter()
        .filter_map(|site| dunce::canonicalize(site).ok())
        .collect::<Vec<_>>();
    let files = search.files(&Index::read(&roots)?)?;
    Ok(archived(files, &search.namespaces, outside))
}

/// Return the source file of the module `name` in the program's directory
/// `root`, as an import in the program on Python `python` finds it, or
/// `None` if the program has no such module.
///
/// # Errors
///
/// Returns an error if `root` cannot be read.
pub(crate) fn local(
    db: &dyn Db,
    root: &SystemPath,
    python: PythonVersion,
    name: &ModuleName,
) -> Result<Option<File>> {
    let search_paths = SearchPathSettings::new(vec![root.to_path_buf()])
        .to_search_paths(db.system(), db.vendored(), &FallibleStrategy)
        .with_context(|| format!("cannot read {root}"))?;
    let resolver = ResolverEnvironment::new(db, python, search_paths);
    Ok(
        ty_module_resolver::resolve_real_module_confident(db, resolver, name)
            .filter(|module| {
                module
                    .search_path(db)
                    .is_some_and(SearchPath::is_first_party)
            })
            .and_then(|module| module.file(db)),
    )
}

// The files with their archive names, sorted, without those the archive
// holds from elsewhere, and the directories above them and the namespace
// packages.
fn archived(
    mut files: BTreeMap<String, PathBuf>,
    namespaces: &BTreeSet<String>,
    outside: impl Fn(&str) -> bool,
) -> Vec<(PathBuf, String)> {
    files.retain(|name, _| {
        name.starts_with("ferropy-licenses/") || name != "__main__.py" && outside(top(name))
    });
    let mut directories = BTreeSet::new();
    for name in files.keys().chain(namespaces) {
        let mut parent = name.as_str();
        while let Some((above, _)) = parent.rsplit_once('/') {
            directories.insert(format!("{above}/"));
            parent = above;
        }
    }
    for namespace in namespaces {
        if outside(top(namespace)) {
            directories.insert(format!("{namespace}/"));
        }
    }
    files.extend(directories.into_iter().map(|name| (name, PathBuf::new())));
    files.into_iter().map(|(name, path)| (path, name)).collect()
}

// The walk from the program's imports through the installed modules they
// reach.
struct Search<'db> {
    db: &'db dyn Db,
    root: &'db SystemPath,
    resolver: ResolverEnvironment<'db>,
    minor: u8,
    missing: &'db [&'db str],
    program: HashSet<File>,
    archives: Vec<Archive>,
    // Each import in the program, and each module `--include` names.
    origins: Vec<Origin>,
    queue: VecDeque<Import>,
    // Each module queued so far, and whether only imports that run in
    // functions lead to it.
    seen: HashMap<ModuleName, bool>,
    // Each reached installed file, with its archive name and origin.
    reached: Vec<(SystemPathBuf, String, usize)>,
    namespaces: BTreeSet<String>,
    rejected: Vec<(usize, String)>,
    // Each `--include` that names no module.
    unknown: Vec<usize>,
}

// What leads to a module: an import in the program, at `site`, or an
// `--include`, without one.
struct Origin {
    site: Option<(File, TextRange)>,
    name: String,
}

impl Origin {
    // The origin as a rejection names it.
    fn what(&self) -> String {
        match self.site {
            Some(_) => format!("importing `{}`", self.name),
            None => format!("`--include {}`", self.name),
        }
    }
}

// A module to find.
struct Import {
    name: ModuleName,
    // The file that imports it.
    file: File,
    // The import in the program that leads to it.
    origin: usize,
    // Whether an installed module imports it.
    installed: bool,
    // Whether only imports in functions of installed modules lead to it.
    deferred: bool,
}

impl Search<'_> {
    // Follow the imports of the program's modules and the modules `include`
    // names, which resolve as imports in the entry file do.
    fn run(&mut self, program: &[(File, &[Stmt])], include: &[ModuleName]) -> Result<()> {
        for &(file, body) in program {
            for stmt in program::import_statements(body, Reach::Runtime) {
                for (name, range) in self.candidates(file, stmt) {
                    if self.queues(&name, false) {
                        self.origins.push(Origin {
                            site: Some((file, range)),
                            name: name.to_string(),
                        });
                        self.queue.push_back(Import {
                            name,
                            file,
                            origin: self.origins.len() - 1,
                            installed: false,
                            deferred: false,
                        });
                    }
                }
            }
        }
        for name in include {
            self.origins.push(Origin {
                site: None,
                name: name.to_string(),
            });
            let origin = self.origins.len() - 1;
            // The named module is found again even when an import reached
            // it, which may be one the program guards, so that the include
            // must name a module itself.
            for ancestor in name.ancestors() {
                if self.queues(&ancestor, false) || ancestor == *name {
                    self.queue.push_back(Import {
                        name: ancestor,
                        file: program[0].0,
                        origin,
                        installed: false,
                        deferred: false,
                    });
                }
            }
        }
        while let Some(import) = self.queue.pop_front() {
            self.visit(&import)?;
        }
        Ok(())
    }

    // Record an import of `name`, and tell whether to find the module: the
    // first time, or again when an import outside functions reaches a
    // module that only imports in functions reached before.
    fn queues(&mut self, name: &ModuleName, deferred: bool) -> bool {
        if self
            .seen
            .get(name)
            .is_some_and(|&only_deferred| deferred || !only_deferred)
        {
            return false;
        }
        self.seen.insert(name.clone(), deferred);
        true
    }

    // Report the first rejection of each import in the program, and tell
    // whether there is one.
    fn report(&mut self, report: &mut Report) -> bool {
        let mut reported = HashSet::new();
        self.rejected.sort_by_key(|(origin, _)| *origin);
        for (origin, construct) in &self.rejected {
            if reported.insert(*origin) {
                let message = syntax::Unsupported::new(construct.clone(), false).message();
                match self.origins[*origin].site {
                    Some((file, range)) => {
                        report.add(file, range, "unsupported-syntax", message);
                    }
                    None => report.error("unsupported-syntax", message),
                }
            }
        }
        for &origin in &self.unknown {
            if reported.insert(origin) {
                let construct = format!(
                    "{} without such a module in the program, its Python environment or the \
                     standard library",
                    self.origins[origin].what()
                );
                report.error(
                    "unresolved-import",
                    syntax::Unsupported::new(construct, false).message(),
                );
            }
        }
        !(self.rejected.is_empty() && self.unknown.is_empty())
    }

    // The modules an import statement in `file` loads, with the range that
    // names each: the packages above them too, and for `from a import b`
    // the submodule `a.b`, which may instead be a name `a` defines.
    fn candidates(&self, file: File, stmt: &Stmt) -> Vec<(ModuleName, TextRange)> {
        let mut found = Vec::new();
        let mut add = |name: ModuleName, range| {
            found.extend(name.ancestors().map(|ancestor| (ancestor, range)));
        };
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    if let Some(name) = ModuleName::new(alias.name.as_str()) {
                        add(name, alias.range());
                    }
                }
            }
            Stmt::ImportFrom(import) => {
                let importing = ImportingFile::File(file, self.resolver);
                let Ok(base) = ModuleName::from_import_statement(self.db, importing, import) else {
                    return found;
                };
                for alias in &import.names {
                    if let Some(name) = ModuleName::new(alias.name.as_str()) {
                        add(base.join(&name), alias.range());
                    }
                }
                add(base, import.range());
            }
            _ => {}
        }
        found
    }

    // Resolve `name` as an import in `file` runs. ty's runtime mode keeps
    // `typing_extensions` for its own stubs, so a miss falls back to the
    // mode that finds another copy. That mode also guesses from the
    // directories below the program's, which the interpreter does not
    // search, so only the program's directory itself counts among them.
    fn resolve(&self, file: File, name: &ModuleName) -> Option<Module<'_>> {
        ty_module_resolver::resolve_real_module_confident(self.db, self.resolver, name).or_else(
            || {
                let importing = ImportingFile::File(file, self.resolver);
                ty_module_resolver::resolve_real_shadowable_module(self.db, importing, name).filter(
                    |module| {
                        module.search_path(self.db).is_some_and(|path| {
                            !path.is_first_party() || path.as_system_path() == Some(self.root)
                        })
                    },
                )
            },
        )
    }

    // Find the module `import` names and queue the modules an installed
    // source file imports.
    fn visit(&mut self, import: &Import) -> Result<()> {
        let &Import {
            ref name,
            file,
            origin,
            installed,
            deferred,
        } = import;
        let db = self.db;
        let what = self.origins[origin].what();
        let top = name.first_component();
        // The program's own imports of missing packages are reported where
        // the program is loaded.
        let included = self.origins[origin].site.is_none();
        if installed && self.missing.contains(&top) {
            if deferred {
                return Ok(());
            }
            self.rejected
                .push((origin, format!("{what}, which imports `{top}`, {EMBEDDED}")));
            return Ok(());
        }
        if included && self.missing.contains(&top) {
            self.rejected.push((origin, format!("{what} {EMBEDDED}")));
            return Ok(());
        }
        let module = self.resolve(file, name);
        if let Some(module) = module
            && module
                .search_path(db)
                .is_some_and(SearchPath::is_first_party)
        {
            if installed
                && module
                    .file(db)
                    .is_some_and(|file| !self.program.contains(&file))
            {
                self.rejected.push((
                    origin,
                    format!(
                        "{what}, which imports `{top}` from the program's directory, {EMBEDDED}"
                    ),
                ));
            }
            return Ok(());
        }
        if sys::is_known_standard_library(self.minor, top) {
            return Ok(());
        }
        let Some(module) = module else {
            if !deferred && let Some(needed) = self.absent(file, name)? {
                self.rejected
                    .push((origin, format!("{what}, which needs {needed}, {EMBEDDED}")));
            } else if included && !installed {
                self.unknown.push(origin);
            }
            return Ok(());
        };
        let (Some(source), Some(search_path)) = (module.file(db), module.search_path(db)) else {
            self.namespaces.insert(name.as_str().replace('.', "/"));
            return Ok(());
        };
        let path = source
            .path(db)
            .as_system_path()
            .context("an installed module is not on disk")?;
        let archived = search_path
            .as_system_path()
            .and_then(|root| path.strip_prefix(root).ok())
            .context("an installed module lies outside its search path")?
            .as_str()
            .replace('\\', "/");
        self.reached.push((path.to_path_buf(), archived, origin));
        let bytes =
            disk::read(path.as_std_path())?.with_context(|| format!("cannot read {path}"))?;
        match source::parse(&bytes) {
            Ok(parsed) => {
                let body = parsed.as_ref().map_or(&[][..], |parsed| parsed.suite());
                for (stmt, in_function) in program::runtime_imports(body) {
                    let deferred = deferred || in_function;
                    for (imported, _) in self.candidates(source, stmt) {
                        if self.queues(&imported, deferred) {
                            self.queue.push_back(Import {
                                name: imported,
                                file: source,
                                origin,
                                installed: true,
                                deferred,
                            });
                        }
                    }
                }
            }
            Err(encoding) => self.rejected.push((
                origin,
                format!(
                    "{what}, which runs `{name}` from source that declares the `{encoding}` \
                     encoding, {EMBEDDED}"
                ),
            )),
        }
        Ok(())
    }

    // What ty finds no source for `name` in: a compiled extension module, a
    // module installed only as bytecode, or a zip archive. None if nothing
    // provides it, as for a name a `from` import reads from its module.
    fn absent(&self, file: File, name: &ModuleName) -> Result<Option<String>> {
        let stem = name.last_component();
        let directories = if let Some(parent) = name.parent() {
            let Some(package) = self.resolve(file, &parent) else {
                return Ok(None);
            };
            package
                .package_directories(self.db, ModuleResolveMode::Runtime)
                .unwrap_or_default()
        } else {
            if let Some(archive) = self.archives.iter().find(|archive| archive.holds(stem)) {
                return Ok(Some(format!(
                    "the module `{name}` that is installed in the archive `{}`",
                    archive.path.display()
                )));
            }
            ty_module_resolver::system_module_search_paths(self.db, self.resolver)
                .map(SystemPath::to_path_buf)
                .collect()
        };
        for directory in directories {
            let directory = directory.as_std_path();
            for (names, stem) in [
                (disk::names(directory)?, stem),
                (disk::names(&directory.join(stem))?, "__init__"),
            ] {
                let compiled = |name: &String| {
                    let extension = Path::new(name).extension().and_then(OsStr::to_str);
                    matches!(extension, Some("so" | "pyd")) && name.split('.').next() == Some(stem)
                };
                if names.iter().any(compiled) {
                    return Ok(Some(format!("the compiled extension module `{name}`")));
                }
                if names.contains(&format!("{stem}.pyc")) {
                    return Ok(Some(format!(
                        "the module `{name}` that is installed only as bytecode"
                    )));
                }
            }
        }
        Ok(None)
    }

    // Each reached file and the files of the distributions that record
    // them, by archive name. The file ty resolved wins over another
    // distribution's file of the same name.
    fn files(&self, index: &Index) -> Result<BTreeMap<String, PathBuf>> {
        let mut files = BTreeMap::new();
        let mut owners = BTreeSet::new();
        for (path, name, _) in &self.reached {
            files.insert(name.clone(), path.clone().into_std_path_buf());
            if let Ok(canonical) = dunce::canonicalize(path)
                && let Some(owner) = index.owner(&canonical)
            {
                owners.insert(owner);
            }
        }
        for owner in owners {
            for (path, name) in index.files(owner)? {
                files.entry(name).or_insert(path);
            }
        }
        Ok(files)
    }
}

fn top(name: &str) -> &str {
    name.split(['.', '/']).next().unwrap_or(name)
}
