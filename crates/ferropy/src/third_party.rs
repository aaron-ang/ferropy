//! Find the installed packages a fallback program imports, and the files the
//! archive needs from them.
//!
//! ty resolves each import of the program's modules, and of the installed
//! modules they reach in turn, to the source file the interpreter runs,
//! unless the interpreter finds a compiled extension module of that name
//! first. The archive holds each reached file and the distribution that
//! records it: its other files, such as package data, shared libraries, its
//! `.dist-info` and its licenses. Each reached extension module must load
//! in the embedded interpreter with the libraries the archive holds.
//!
//! An import in a function of an installed module, or in a module only such
//! imports reach, may need a module the archive cannot serve. The binary
//! then raises `ImportError` if the function runs, even where `CPython`
//! would find the module, since the walk cannot tell whether the program
//! calls it. Libraries import optional dependencies this way. The program's
//! own imports must all be served.

mod archive;
mod disk;
mod native;
mod record;
mod source;

use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    ffi::OsStr,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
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

pub(crate) use self::native::Target;

use self::{archive::Archive, native::Extension, record::Index};
use crate::db::TranspilerDb;
use crate::diagnostics::Report;
use crate::program::{self, Reach};
use crate::python_version::Environment;
use crate::syntax;

const EMBEDDED: &str = "in a program that runs in the embedded interpreter";

/// Modules available in a specific build of `CPython`.
pub(crate) struct StandardLibrary {
    /// The directory of Python sources.
    pub(crate) root: SystemPathBuf,
    /// Built-in and dynamically loaded extension modules.
    pub(crate) extensions: HashSet<String>,
}

/// Find the installed modules that the program in the directory `root`,
/// given as each of its modules with its statements, imports when it runs
/// on Python `python`, with the modules `include` names, and report each
/// import the archive cannot serve that runs as the program starts, such as
/// one of a standard library package in `missing`. `target` describes the
/// interpreter that runs the program, which only an extension module needs.
/// `stdlib` describes its standard library, which only an include of a
/// standard library module needs. Return the files the archive needs, with
/// their archive names; a name ending in a slash is a directory.
///
/// # Errors
///
/// Returns an error if the program's Python environment or an installed
/// file cannot be read, or the errors of `target` or `stdlib`.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is an independent input of the walk"
)]
pub(crate) fn installed(
    db: &dyn Db,
    root: &SystemPath,
    program: &[(File, &[Stmt])],
    python: PythonVersion,
    missing: &[&str],
    include: &[ModuleName],
    target: &dyn Fn() -> Result<Target>,
    stdlib: &dyn Fn() -> Result<StandardLibrary>,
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
    // Ruff knows top-level names across platforms. For explicit includes,
    // ask ty to resolve the full name against this build's Python sources.
    let library = include
        .iter()
        .any(|name| {
            let top = name.first_component();
            sys::is_known_standard_library(python.minor, top) && !missing.contains(&top)
        })
        .then(stdlib)
        .transpose()?;
    let search_paths = SearchPathSettings {
        real_stdlib_path: library.as_ref().map(|library| library.root.clone()),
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
        target,
        described: OnceCell::new(),
        stdlib_extensions: library.map_or_default(|library| library.extensions),
        program: program.iter().map(|(file, _)| *file).collect(),
        archives,
        origins: Vec::new(),
        queue: VecDeque::new(),
        seen: HashMap::new(),
        reached: Vec::new(),
        extensions: Vec::new(),
        imported: 0,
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
    let roots = sites
        .iter()
        .filter_map(|site| dunce::canonicalize(site).ok())
        .collect::<Vec<_>>();
    let mut files = if search.reached.is_empty() {
        BTreeMap::new()
    } else {
        let index = Index::read(&roots)?;
        search.native(&index, program[0].0)?;
        search.files(&index)?
    };
    // The program's own modules and the standard library win over installed
    // files of the same top-level name, so extension modules load without
    // those.
    files.retain(|name, _| {
        name.starts_with("ferropy-licenses/") || name != "__main__.py" && outside(top(name))
    });
    search.check(&files)?;
    if search.report(report) || files.is_empty() && search.namespaces.is_empty() {
        return Ok(Vec::new());
    }
    Ok(archived(files, &search.namespaces, outside))
}

/// Resolve a runtime import from the program's own directory.
pub(crate) fn local<'db>(
    db: &'db TranspilerDb,
    root: &SystemPath,
    file: File,
    name: &ModuleName,
) -> Option<Module<'db>> {
    resolve(db, db.program().resolver_environment(db), root, file, name).filter(|module| {
        module
            .search_path(db)
            .is_some_and(SearchPath::is_first_party)
    })
}

// Resolve `name` as an import in `file` runs. ty's runtime mode keeps
// `typing_extensions` for its own stubs, so a miss falls back to the
// mode that finds another copy. That mode also guesses from the
// directories below the program's, which the interpreter does not
// search, so only the program's directory itself counts among them.
fn resolve<'db>(
    db: &'db dyn Db,
    resolver: ResolverEnvironment<'db>,
    root: &SystemPath,
    file: File,
    name: &ModuleName,
) -> Option<Module<'db>> {
    ty_module_resolver::resolve_real_module_confident(db, resolver, name).or_else(|| {
        let importing = ImportingFile::File(file, resolver);
        ty_module_resolver::resolve_real_shadowable_module(db, importing, name).filter(|module| {
            module
                .search_path(db)
                .is_some_and(|path| !path.is_first_party() || path.as_system_path() == Some(root))
        })
    })
}

// The files with their archive names, sorted, and the directories above
// them and the namespace packages that the archive holds from nowhere else.
fn archived(
    mut files: BTreeMap<String, PathBuf>,
    namespaces: &BTreeSet<String>,
    outside: impl Fn(&str) -> bool,
) -> Vec<(PathBuf, String)> {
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
    target: &'db dyn Fn() -> Result<Target>,
    described: OnceCell<Target>,
    stdlib_extensions: HashSet<String>,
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
    // Each reached extension module, with its archive name, the search path
    // that holds it, its origin and whether only imports in functions lead
    // to it.
    extensions: Vec<(SystemPathBuf, String, SystemPathBuf, usize, bool)>,
    // How many of `extensions` the program's imports reach, before the
    // walk of native distributions.
    imported: usize,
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

    // A standard library module needs no files from the environment.
    // Only an explicit include has to exist. An installed distribution
    // may guard an import of a module for a different platform.
    fn standard_library(&mut self, import: &Import, path: Option<&SearchPath>) -> bool {
        // The frozen `os` module registers the platform's path module as
        // `os.path` in sys.modules. It has no file or extension of that name.
        if path.is_some_and(SearchPath::is_standard_library) || import.name.as_str() == "os.path" {
            return true;
        }
        if !sys::is_known_standard_library(self.minor, import.name.first_component()) {
            return false;
        }
        if !import.installed
            && self.origins[import.origin].site.is_none()
            && !self.stdlib_extensions.contains(import.name.as_str())
        {
            self.unknown.push(import.origin);
        }
        true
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
        let module = resolve(self.db, self.resolver, self.root, file, name);
        let search_path = module.and_then(|module| module.search_path(db));
        if let Some(module) = module
            && search_path.is_some_and(SearchPath::is_first_party)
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
        if self.standard_library(import, search_path) {
            return Ok(());
        }
        let Some(module) = module else {
            match self.absent(file, name)? {
                Some(absent) => self.provide(absent, origin, &what, deferred),
                None if included && !installed => self.unknown.push(origin),
                None => {}
            }
            return Ok(());
        };
        let (Some(source), Some(search_path)) = (module.file(db), search_path) else {
            return self.namespace(file, name, origin, &what, deferred);
        };
        let path = source
            .path(db)
            .as_system_path()
            .context("an installed module is not on disk")?;
        let root = search_path
            .as_system_path()
            .context("an installed module is not on disk")?;
        if let Some(compiled) = self.beside(file, name, path, root)? {
            self.provide(compiled, origin, &what, deferred);
            return Ok(());
        }
        self.reached
            .push((path.to_path_buf(), archive_name(path, root)?, origin));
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

    // What provides `name`, for which ty finds no source: a compiled
    // extension module that the interpreter loads, or what it cannot run
    // instead, as an extension module for another release, a module
    // installed only as bytecode or a zip archive. None if nothing provides
    // it, as for a name a `from` import reads from its module.
    fn absent(&self, file: File, name: &ModuleName) -> Result<Option<Absent>> {
        let stem = name.last_component();
        if name.parent().is_none()
            && let Some(archive) = self.archives.iter().find(|archive| archive.holds(stem))
        {
            return Ok(Some(Absent::Needs(format!(
                "the module `{name}` that is installed in the archive `{}`",
                archive.path.display()
            ))));
        }
        for (directory, root) in self.directories(file, name) {
            if let Some(extension) = self.extension(&directory, stem)? {
                return Absent::from(extension, &root).map(Some);
            }
            let directory = directory.as_std_path();
            for (names, stem) in [
                (disk::names(directory)?, stem),
                (disk::names(&directory.join(stem))?, "__init__"),
            ] {
                if let Some(compiled) = names.iter().find(|name| compiled(name, stem)) {
                    return Ok(Some(Absent::Needs(format!(
                        "`{compiled}`, a compiled extension module for another Python release \
                         or platform"
                    ))));
                }
                if names.contains(&format!("{stem}.pyc")) {
                    return Ok(Some(Absent::Needs(format!(
                        "the module `{name}` that is installed only as bytecode"
                    ))));
                }
            }
        }
        Ok(None)
    }

    // Each directory that may hold the module `name`, imported in `file`,
    // with the search path that holds it: a portion of a namespace package
    // can lie in any.
    fn directories(&self, file: File, name: &ModuleName) -> Vec<(SystemPathBuf, SystemPathBuf)> {
        let search_paths: Vec<_> =
            ty_module_resolver::system_module_search_paths(self.db, self.resolver).collect();
        let Some(parent) = name.parent() else {
            return search_paths
                .iter()
                .map(|path| (path.to_path_buf(), path.to_path_buf()))
                .collect();
        };
        let Some(package) = resolve(self.db, self.resolver, self.root, file, &parent) else {
            return Vec::new();
        };
        package
            .package_directories(self.db, ModuleResolveMode::Runtime)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|directory| {
                let root = search_paths
                    .iter()
                    .filter(|path| directory.starts_with(path))
                    .max_by_key(|path| path.components().count())?
                    .to_path_buf();
                Some((directory, root))
            })
            .collect()
    }

    // Record the namespace package `name`, imported in `file`, or reach the
    // extension module that the interpreter loads instead, for the import
    // `origin`, named `what`. ty takes a directory without `__init__` for a
    // portion of a namespace package, but the interpreter prefers a module
    // of the same name in any directory of the search.
    fn namespace(
        &mut self,
        file: File,
        name: &ModuleName,
        origin: usize,
        what: &str,
        deferred: bool,
    ) -> Result<()> {
        for (directory, root) in self.directories(file, name) {
            if let Some(extension) = self.extension(&directory, name.last_component())? {
                self.provide(Absent::from(extension, &root)?, origin, what, deferred);
                return Ok(());
            }
        }
        self.namespaces.insert(name.as_str().replace('.', "/"));
        Ok(())
    }

    // The extension module that the interpreter loads instead of the source
    // file `path` of the module `name`, imported in `file`, which the search
    // path `root` holds: one beside it, or in a directory of a search path
    // that the interpreter searches first.
    fn beside(
        &self,
        file: File,
        name: &ModuleName,
        path: &SystemPath,
        root: &SystemPath,
    ) -> Result<Option<Absent>> {
        let stem = name.last_component();
        for (directory, holder) in self.directories(file, name) {
            if holder.as_path() == root {
                break;
            }
            if let Some(extension) = self.extension(&directory, stem)? {
                return Absent::from(extension, &holder).map(Some);
            }
        }
        let package = path.file_stem() == Some("__init__");
        let directory = path
            .parent()
            .and_then(|parent| {
                if package {
                    parent.parent()
                } else {
                    Some(parent)
                }
            })
            .context("an installed module has no directory")?;
        self.extension(directory, stem)?
            .map(|extension| Absent::from(extension, root))
            .transpose()
    }

    // Reach the extension module that provides a module, or reject what
    // the interpreter cannot run, for the import `origin`, named `what`,
    // unless only imports in functions lead to it.
    fn provide(&mut self, absent: Absent, origin: usize, what: &str, deferred: bool) {
        match absent {
            Absent::Extension(path, archived, root) => {
                self.reached.push((path.clone(), archived.clone(), origin));
                self.extensions
                    .push((path, archived, root, origin, deferred));
            }
            Absent::Needs(_) if deferred => {}
            Absent::Needs(needed) => self
                .rejected
                .push((origin, format!("{what}, which needs {needed}, {EMBEDDED}"))),
        }
    }

    // The extension module `stem` that the interpreter loads from
    // `directory`. Only a directory with a file that may be one needs the
    // interpreter's description.
    fn extension(&self, directory: &SystemPath, stem: &str) -> Result<Option<Extension>> {
        let directory = directory.as_std_path();
        let candidate = disk::names(directory)?
            .iter()
            .any(|name| compiled(name, stem))
            || disk::names(&directory.join(stem))?
                .iter()
                .any(|name| compiled(name, "__init__"));
        if !candidate {
            return Ok(None);
        }
        let target = if let Some(target) = self.described.get() {
            target
        } else {
            let target = (self.target)()?;
            self.described.get_or_init(|| target)
        };
        target.find(directory, stem)
    }

    // Walk every module of the distributions whose extension modules the
    // program's imports reach, as imports in `entry` resolve, since
    // compiled code imports modules that no source names. Such modules may
    // import what the environment or the binary lacks, as optional imports
    // do, so no import this walk reaches is rejected, and no extension
    // module it reaches is checked or has its own distribution walked. A
    // file that cannot be read still fails the build, as anywhere in the
    // environment.
    fn native(&mut self, index: &Index, entry: File) -> Result<()> {
        self.imported = self.extensions.len();
        let (rejected, unknown) = (self.rejected.len(), self.unknown.len());
        let owners: BTreeMap<_, _> = self
            .extensions
            .iter()
            .filter_map(|(path, _, _, origin, _)| {
                let owner = index.owner(&dunce::canonicalize(path).ok()?)?;
                Some((owner, *origin))
            })
            .collect();
        for (owner, origin) in owners {
            for (_, name) in index.files(owner)? {
                if let Some(module) = module_name(&name)
                    && self.queues(&module, true)
                {
                    self.queue.push_back(Import {
                        name: module,
                        file: entry,
                        origin,
                        installed: true,
                        deferred: true,
                    });
                }
            }
        }
        while let Some(import) = self.queue.pop_front() {
            self.visit(&import)?;
        }
        self.rejected.truncate(rejected);
        self.unknown.truncate(unknown);
        Ok(())
    }

    // Reject each reached extension module that cannot load from the
    // archive's `files`, as the interpreter's platform, its C API and the
    // libraries the archive holds tell, unless only imports in functions
    // lead to it. The modules that `native` adds by walking a distribution
    // are not checked, since no import is known to reach them.
    fn check(&mut self, files: &BTreeMap<String, PathBuf>) -> Result<()> {
        let Some(target) = self.described.get() else {
            return Ok(());
        };
        let bundled: HashSet<PathBuf> = files
            .values()
            .filter_map(|path| dunce::canonicalize(path).ok())
            .collect();
        for (path, name, root, origin, deferred) in &self.extensions[..self.imported] {
            if *deferred {
                continue;
            }
            if let Some(needed) =
                target.check(path.as_std_path(), name, root.as_std_path(), &bundled)?
            {
                let what = self.origins[*origin].what();
                self.rejected
                    .push((*origin, format!("{what}, which needs {needed}, {EMBEDDED}")));
            }
        }
        Ok(())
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

// What provides a module that ty finds no source for.
enum Absent {
    // An extension module the interpreter loads, with its archive name and
    // the search path that holds it.
    Extension(SystemPathBuf, String, SystemPathBuf),
    // What the interpreter cannot run, as a rejection names it.
    Needs(String),
}

// Report whether the file `name` may be a compiled extension module
// `stem`, whatever release or platform it is for.
fn compiled(name: &str, stem: &str) -> bool {
    let extension = Path::new(name).extension().and_then(OsStr::to_str);
    matches!(extension, Some("so" | "pyd")) && name.split('.').next() == Some(stem)
}

impl Absent {
    // An extension module of the search path `root`.
    fn from(extension: Extension, root: &SystemPath) -> Result<Self> {
        Ok(match extension {
            Extension::Loads(path) => {
                let path = SystemPathBuf::from_path_buf(path)
                    .map_err(|path| anyhow!("{} is not valid UTF-8", path.display()))?;
                let name = archive_name(&path, root)?;
                Self::Extension(path, name, root.to_path_buf())
            }
            Extension::Refused(reason) => Self::Needs(reason),
        })
    }
}

// The archive name of the installed file `path` of the search path `root`.
fn archive_name(path: &SystemPath, root: &SystemPath) -> Result<String> {
    Ok(path
        .strip_prefix(root)
        .context("an installed module lies outside its search path")?
        .as_str()
        .replace('\\', "/"))
}

// The module of the source file with the archive name `name`, if it is one
// an import can name.
fn module_name(name: &str) -> Option<ModuleName> {
    let module = name.strip_suffix(".py")?;
    let module = module.strip_suffix("/__init__").unwrap_or(module);
    ModuleName::new(&module.replace('/', "."))
}

fn top(name: &str) -> &str {
    name.split(['.', '/']).next().unwrap_or(name)
}
