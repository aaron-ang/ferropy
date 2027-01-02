mod extensions;
mod locate;

use std::{
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    ffi::OsStr,
    iter,
    path::{Path, PathBuf},
    slice,
};

use anyhow::{Context, Result};
use pep508_rs::PackageName;
use ruff_db::{
    files::{self, File},
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{PythonVersion, Stmt};
use ruff_python_stdlib::sys;
use ruff_text_size::{Ranged, TextRange};
use ty_module_resolver::{
    FallibleStrategy, ImportingFile, ModuleName, ResolverEnvironment, SearchPath,
    SearchPathSettings,
};
use ty_python_semantic::Db;

use self::locate::{Found, Place};
use super::record::Index;
use super::{
    EMBEDDED, Installed, Location, StandardLibrary, Target, archived, disk, resolve, source, top,
};
use crate::analysis::Model;
use crate::analysis::dead::Dead;
use crate::diagnostics::{self, Report};
use crate::program::{self, Load};
use crate::python_version::{self, Environment};
use crate::syntax;

/// Find the installed modules that the program in the directory `root`,
/// given as each of its modules with whether only doctest examples import
/// it, imports when it runs on Python `python`, with the
/// modules `include` names and, if `doctests`, those its doctest examples
/// import, and report each import the archive cannot serve that runs as the
/// program starts, such as one of a standard library package in `missing`. `target` describes the
/// interpreter that runs the program, which only an extension module needs.
/// `stdlib` describes its standard library, which only an include of a
/// standard library module needs. `embedded_roots` supplies compiler-owned
/// Python modules after the program's directory.
///
/// # Errors
///
/// Returns an error if the program's Python environment or an installed
/// file cannot be read, or the errors of `target`, `stdlib` or `decode`.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is an independent input of the walk"
)]
pub(crate) fn installed(
    db: &dyn Db,
    root: &SystemPath,
    embedded_roots: &[SystemPathBuf],
    program: &[(&program::Module, bool)],
    doctests: bool,
    python: PythonVersion,
    missing: &[&str],
    include: &[ModuleName],
    target: &dyn Fn() -> Result<Target>,
    stdlib: &dyn Fn() -> Result<StandardLibrary>,
    decode: &dyn Fn(&SystemPath) -> Result<Option<String>>,
    report: &mut Report,
) -> Result<Installed> {
    let entry = program[0]
        .0
        .model
        .file()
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
        src_roots: iter::once(root.to_path_buf())
            .chain(embedded_roots.iter().cloned())
            .collect(),
        site_packages_paths: sites.clone(),
        ..SearchPathSettings::empty()
    }
    .to_search_paths(db.system(), db.vendored(), &FallibleStrategy)
    .with_context(|| match &environment {
        Some(environment) => format!("cannot read {}", environment.origin()),
        None => format!("cannot read {root}"),
    })?;
    let resolver = ResolverEnvironment::new(db, python, search_paths);
    let path = locate::path(
        ty_module_resolver::system_module_search_paths(db, resolver),
        &sites,
    )?;
    let mut search = Search {
        db,
        root,
        embedded_roots,
        resolver,
        minor: python.minor,
        missing,
        target,
        decode,
        described: OnceCell::new(),
        stdlib_extensions: library.map_or_default(|library| library.extensions),
        program: program
            .iter()
            .map(|(module, doctest)| (module.model.file(), *doctest))
            .collect(),
        path,
        located: RefCell::default(),
        origins: Vec::new(),
        queue: VecDeque::new(),
        seen: HashMap::new(),
        reached: Vec::new(),
        syntax: HashSet::new(),
        extensions: Vec::new(),
        imported: 0,
        required: BTreeSet::new(),
        namespaces: BTreeSet::new(),
        standard_library: BTreeSet::new(),
        rejected: Vec::new(),
        unknown: Vec::new(),
        warnings: Vec::new(),
    };
    search.run(program, doctests.then_some(python), include)?;
    // Walking the distributions of extension modules reaches more of the
    // standard library, but no import is known to run there.
    let standard_library = search.standard_library.clone();
    search.environment(environment.as_ref(), python);
    let mut files = search.bundled(
        &sites,
        program[0].0.model.file(),
        python_version::project_name(entry)?.as_ref(),
    )?;
    // The entry file runs as `__main__.py`. The standard library wins over
    // installed files of the same top-level name, so extension modules load
    // without those.
    files.retain(|(location, name), _| match location {
        Location::Program => name != "__main__.py",
        Location::Site(_) => {
            let directory = name.split('/').next().unwrap_or_default();
            directory.ends_with(".dist-info")
                || !sys::is_known_standard_library(python.minor, top(name))
        }
        Location::Licenses => true,
    });
    search.check(&files)?;
    let files = if search.report(report) || files.is_empty() && search.namespaces.is_empty() {
        Vec::new()
    } else {
        archived(files, &search.namespaces)
    };
    Ok(Installed {
        files,
        standard_library,
        warnings: search.warnings,
    })
}

struct Search<'db> {
    db: &'db dyn Db,
    root: &'db SystemPath,
    embedded_roots: &'db [SystemPathBuf],
    resolver: ResolverEnvironment<'db>,
    minor: u8,
    missing: &'db [&'db str],
    target: &'db dyn Fn() -> Result<Target>,
    decode: &'db dyn Fn(&SystemPath) -> Result<Option<String>>,
    described: OnceCell<Target>,
    stdlib_extensions: HashSet<String>,
    program: HashMap<File, bool>,
    // The entries of `sys.path`, but for the standard library's.
    path: Vec<Place>,
    located: RefCell<HashMap<ModuleName, Option<Found>>>,
    origins: Vec<Origin>,
    queue: VecDeque<Import>,
    // Track deferred reachability separately for doctest and ordinary origins.
    seen: HashMap<(ModuleName, bool), bool>,
    reached: Vec<(SystemPathBuf, (Location, String), usize)>,
    syntax: HashSet<File>,
    extensions: Vec<(SystemPathBuf, String, SystemPathBuf, usize, bool)>,
    // How many of `extensions` the program's imports reach, before the
    // walk of native distributions.
    imported: usize,
    // The distributions that compiled code may import.
    required: BTreeSet<usize>,
    // The directories that packages without one `__init__` span.
    namespaces: BTreeSet<(Location, String)>,
    // The top-level names of the standard library modules reached.
    standard_library: BTreeSet<String>,
    rejected: Vec<(usize, String)>,
    unknown: Vec<usize>,
    warnings: Vec<String>,
}

// What leads to a module: an import in the program, at `site`, or an
// `--include`, without one, and whether only a doctest example runs it.
struct Origin {
    site: Option<(File, TextRange)>,
    name: String,
    doctest: bool,
}

impl Origin {
    fn what(&self) -> String {
        match self.site {
            Some(_) => format!("importing `{}`", self.name),
            None => format!("`--include {}`", self.name),
        }
    }
}

struct Import {
    name: ModuleName,
    file: File,
    origin: usize,
    installed: bool,
    // Whether only imports in functions of installed modules or in doctest
    // examples lead to it.
    deferred: bool,
}

impl Search<'_> {
    fn environment(&mut self, environment: Option<&Environment>, python: PythonVersion) {
        // A doctest example that cannot run an installed module fails alone.
        let first = self
            .reached
            .iter()
            .map(|(_, _, origin)| *origin)
            .filter(|&origin| !self.origins[origin].doctest)
            .min();
        if let Some(origin) = first
            && let Some(environment) = environment
            && let Some(release) = environment.release()
            && release.version != python
        {
            self.rejected.push((
                origin,
                format!(
                    "{} from {}, which has Python {}, in a program that targets Python {python}",
                    self.origins[origin].what(),
                    environment.origin(),
                    release.version
                ),
            ));
        }
    }

    // The files of the distributions that hold the reached modules, and of
    // those that their compiled code may import, and the metadata of the
    // program's own `project`, whose modules the program's directory has.
    fn bundled(
        &mut self,
        sites: &[SystemPathBuf],
        entry: File,
        project: Option<&PackageName>,
    ) -> Result<BTreeMap<(Location, String), PathBuf>> {
        if self.reached.is_empty() && project.is_none() {
            return Ok(BTreeMap::new());
        }
        let roots = sites
            .iter()
            .filter_map(|site| dunce::canonicalize(site).ok())
            .collect::<Vec<_>>();
        let index = Index::read(&roots)?;
        self.native(&index, entry)?;
        let mut files = self.files(&index)?;
        if let Some(project) = project {
            if let Some(number) = index.find(project) {
                let location = self.location(index.root(number))?;
                let metadata = index.metadata(number)?;
                files.extend(
                    metadata
                        .into_iter()
                        .map(|(path, name)| (bundled_name(location, name), path)),
                );
            } else if self.reads_metadata() {
                self.warnings.push(format!(
                    "the program's project `{project}` is not installed, so the binary lacks the \
                     metadata that `importlib.metadata` reads"
                ));
            }
        }
        Ok(files)
    }

    // Whether the program or a bundled package imports a module that reads the
    // metadata of distributions.
    fn reads_metadata(&self) -> bool {
        self.seen.keys().any(|(name, _)| {
            matches!(
                name.as_str(),
                "importlib.metadata" | "importlib_metadata" | "pkg_resources"
            )
        })
    }

    pub(super) fn reach(
        &mut self,
        path: SystemPathBuf,
        archived: String,
        root: &SystemPath,
        origin: usize,
    ) -> Result<()> {
        let location = self.location(root.as_std_path())?;
        self.reached.push((path, (location, archived), origin));
        Ok(())
    }

    // The archive's directory for the files of `root`, an entry of
    // `sys.path`. Entries keep their own directories so that packages span
    // them as they do for the interpreter.
    fn location(&self, root: &Path) -> Result<Location> {
        let roots = || {
            self.path.iter().enumerate().filter_map(|(number, place)| {
                if let Place::Directory { root, .. } = place {
                    Some((number, root))
                } else {
                    None
                }
            })
        };
        let (number, entry) = roots()
            .find(|(_, entry)| entry.as_std_path() == root)
            .or_else(|| {
                roots().find(|(_, entry)| {
                    dunce::canonicalize(entry).is_ok_and(|entry| entry.as_path() == root)
                })
            })
            .with_context(|| format!("{} is not on the search path", root.display()))?;
        Ok(
            if entry.as_path() == self.root || self.embedded_roots.contains(entry) {
                Location::Program
            } else {
                Location::Site(number)
            },
        )
    }

    // Take the portions of the package `name`, whose `__init__` is `path`, if
    // it extends its `__path__` over several entries of `sys.path`.
    fn extended(&mut self, name: &ModuleName, path: &SystemPath, origin: usize) -> Result<()> {
        let portions = self.portions(name, path);
        if portions.len() < 2 {
            return Ok(());
        }
        for portion in portions {
            let Place::Directory { path, root } = portion else {
                continue;
            };
            let location = self.location(root.as_std_path())?;
            self.namespaces
                .insert((location, name.as_str().replace('.', "/")));
            // `pkg_resources` passes over a portion without `__init__`.
            let init = path.join("__init__.py");
            if location != Location::Program && disk::is_file(init.as_std_path())? {
                let archived = archive_name(&init, &root)?;
                self.reach(init, archived, &root, origin)?;
            }
        }
        Ok(())
    }

    // Follow the imports of the program's modules, of their doctest examples
    // on the release `doctests` gives if the program runs them, and of the
    // modules `include` names, which resolve as imports in the entry file do.
    // Every import of a module that only doctest examples import runs in one.
    fn run(
        &mut self,
        program: &[(&program::Module, bool)],
        doctests: Option<PythonVersion>,
        include: &[ModuleName],
    ) -> Result<()> {
        for &(module, doctest) in program {
            let file = module.model.file();
            // A doctest example runs only when `doctest` runs it, and a
            // module it cannot import fails only that example, as an import
            // in a function of an installed module does.
            let imports =
                program::imports_with_doctests(module.parsed.suite(), &module.dead, doctests);
            for (stmt, docstring) in imports {
                let deferred = doctest || docstring.is_some();
                for (name, range) in self.candidates(file, &stmt) {
                    if self.queues(&name, deferred, doctest || docstring.is_some()) {
                        self.origins.push(Origin {
                            site: Some((file, docstring.unwrap_or(range))),
                            name: name.to_string(),
                            doctest: deferred,
                        });
                        self.queue.push_back(Import {
                            name,
                            file,
                            origin: self.origins.len() - 1,
                            installed: false,
                            deferred,
                        });
                    }
                }
            }
            for (range, load) in program::loads(&module.model, self.resolver, &module.dead) {
                self.origins.push(Origin {
                    site: Some((file, range)),
                    name: module.name.clone(),
                    doctest,
                });
                self.load(file, range, &load, self.origins.len() - 1)?;
            }
        }
        for name in include {
            self.origins.push(Origin {
                site: None,
                name: name.to_string(),
                doctest: false,
            });
            let origin = self.origins.len() - 1;
            // The named module is found again even when an import reached
            // it, which may be one the program guards, so that the include
            // must name a module itself.
            for ancestor in name.ancestors() {
                if self.queues(&ancestor, false, false) || ancestor == *name {
                    self.queue.push_back(Import {
                        name: ancestor,
                        file: program[0].0.model.file(),
                        origin,
                        installed: false,
                        deferred: false,
                    });
                }
            }
        }
        self.drain()
    }

    fn drain(&mut self) -> Result<()> {
        while let Some(import) = self.queue.pop_front() {
            self.visit(&import)?;
        }
        Ok(())
    }

    // Follow a call in `file` that loads modules by name. Nothing tells
    // whether the call finds or needs them all, so none has to be served. The
    // program already holds its own modules. Installed packages often load a
    // module that their caller names, so only the program's own `__import__`
    // warns.
    fn load(&mut self, file: File, range: TextRange, load: &Load, origin: usize) -> Result<()> {
        let installed = !self.program.contains_key(&file);
        let (loaded, submodules) = match load {
            Load::Modules(names) => (names.as_slice(), Vec::new()),
            Load::Submodules(name) | Load::Submodule(name) => {
                (slice::from_ref(name), self.submodules(name)?)
            }
            Load::UnknownModule => (&[][..], Vec::new()),
            Load::UnknownPackage(function) => {
                let problem = format!("cannot tell which package `pkgutil.{function}` searches");
                self.warn(file, range, &problem);
                return Ok(());
            }
        };
        if !installed
            && submodules.is_empty()
            && matches!(load, Load::Submodule(_) | Load::UnknownModule)
        {
            self.warn(file, range, "cannot tell which module `__import__` loads");
        }
        let names = loaded.iter().flat_map(ModuleName::ancestors);
        for name in names.chain(submodules) {
            let local = super::local(self.db, self.root, file, &name)
                .and_then(|module| module.file(self.db));
            if local.is_some_and(|file| self.program.contains_key(&file)) {
                continue;
            }
            // Invalid syntax fails the call, which the program may handle,
            // while an import of the same file fails the build.
            if let Some(local) = local
                && let Some(path) = local.path(self.db).as_system_path()
                && let model = Model::new(self.db, self.db.program_file(local))
                && Report::invalid_syntax(&model).is_some()
                && let Ok(archived) = archive_name(path, self.root)
            {
                self.reach(path.to_path_buf(), archived, self.root, origin)?;
                continue;
            }
            if self.queues(&name, true, self.origins[origin].doctest) {
                self.queue.push_back(Import {
                    name,
                    file,
                    origin,
                    installed: true,
                    deferred: true,
                });
            }
        }
        Ok(())
    }

    fn warn(&mut self, file: File, range: TextRange, problem: &str) {
        let path = file.path(self.db);
        let directory = self.db.system().current_directory();
        let path = path
            .as_system_path()
            .and_then(|path| path.strip_prefix(directory).ok())
            .map_or_else(|| path.to_string(), ToString::to_string);
        let position = diagnostics::position(self.db, file, range.start());
        self.warnings.push(format!(
            "{path}:{position}: {problem}, so the binary may lack modules; name them with \
             `--include`"
        ));
    }

    // Revisit deferred imports when an eager path reaches them, without
    // allowing a doctest-only path to suppress ordinary validation.
    fn queues(&mut self, name: &ModuleName, deferred: bool, doctest: bool) -> bool {
        let key = (name.clone(), doctest);
        if self
            .seen
            .get(&key)
            .is_some_and(|&only_deferred| deferred || !only_deferred)
        {
            return false;
        }
        self.seen.insert(key, deferred);
        true
    }

    fn report(&mut self, report: &mut Report) -> bool {
        let mut invalid = false;
        for &file in &self.syntax {
            let model = Model::new(self.db, self.db.program_file(file));
            if let Some(syntax) = Report::invalid_syntax(&model) {
                report.extend(syntax);
                invalid = true;
            }
        }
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
        invalid || !(self.rejected.is_empty() && self.unknown.is_empty())
    }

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
    fn in_standard_library(&mut self, import: &Import) -> bool {
        let path = resolve(self.db, self.resolver, self.root, import.file, &import.name)
            .and_then(|module| module.search_path(self.db));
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

    // Whether the program's directory provides `found`, the module `name`,
    // before the standard library. The modules that the interpreter holds
    // come first, and so does a package over a directory without `__init__`.
    fn shadows(&self, name: &ModuleName, found: Option<&Found>) -> Result<bool> {
        if found.and_then(Found::root) != Some(self.root) {
            return Ok(false);
        }
        if matches!(found, Some(Found::Source { .. })) {
            return Ok(true);
        }
        let top = name.first_component();
        let package = match ModuleName::new(top) {
            Some(top) => self.locate(&top)?,
            None => None,
        };
        Ok(package.as_ref().and_then(Found::root) == Some(self.root)
            && !self.interpreter()?.holds(top))
    }

    fn visit(&mut self, import: &Import) -> Result<()> {
        let &Import {
            ref name,
            origin,
            installed,
            deferred,
            ..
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
        let found = self.locate(name)?;
        let local = self.shadows(name, found.as_ref())?;
        if let Some(Found::Source { path, root }) = &found
            && (local || self.embedded_roots.contains(root))
        {
            self.extended(name, path, origin)?;
            let bundled = files::system_path_to_file(db, path)
                .ok()
                .and_then(|file| self.program.get(&file))
                .copied();
            if !installed || bundled.is_some_and(|doctest| !doctest || self.origins[origin].doctest)
            {
                return Ok(());
            }
            if !deferred && bundled.is_none() {
                self.rejected.push((
                    origin,
                    format!(
                        "{what}, which imports `{top}` from the program's directory, {EMBEDDED}"
                    ),
                ));
                return Ok(());
            }
        }
        if !local && self.in_standard_library(import) {
            self.standard_library.insert(top.to_owned());
            return Ok(());
        }
        match found {
            Some(Found::Source { path, root }) => {
                self.extended(name, &path, origin)?;
                self.source(import, &path, &root)?;
            }
            Some(Found::Namespace(portions)) => {
                for portion in portions {
                    if let Place::Directory { root, .. } = portion {
                        let location = self.location(root.as_std_path())?;
                        self.namespaces
                            .insert((location, name.as_str().replace('.', "/")));
                    }
                }
            }
            Some(found) => self.provide(found, name, origin, deferred)?,
            None if included && !installed => self.unknown.push(origin),
            None => {}
        }
        Ok(())
    }

    fn source(&mut self, import: &Import, path: &SystemPath, root: &SystemPath) -> Result<()> {
        let &Import {
            ref name,
            origin,
            deferred,
            ..
        } = import;
        let what = self.origins[origin].what();
        let source = files::system_path_to_file(self.db, path)
            .with_context(|| format!("cannot read {path}"))?;
        if !self.program.contains_key(&source) {
            self.reach(path.to_path_buf(), archive_name(path, root)?, root, origin)?;
        }
        if root == self.root && !self.origins[origin].doctest {
            self.syntax.insert(source);
        }
        let bytes =
            disk::read(path.as_std_path())?.with_context(|| format!("cannot read {path}"))?;
        let parsed = match source::parse(&bytes) {
            Ok(parsed) => parsed,
            Err(encoding) => {
                // Only dependency discovery uses decoded text; the archive keeps the raw bytes.
                let Some(text) = (self.decode)(path)? else {
                    return Ok(());
                };
                if !deferred && !bytes.is_ascii() {
                    self.rejected.push((
                        origin,
                        format!(
                            "{what}, which runs `{name}` from source that declares the `{encoding}` \
                             encoding, {EMBEDDED}"
                        ),
                    ));
                    return Ok(());
                }
                ruff_python_parser::parse_module(&text).ok()
            }
        };
        let body = parsed.as_ref().map_or(&[][..], |parsed| parsed.suite());
        let model = Model::new(self.db, self.db.program_file(source));
        let dead = Dead::in_installed(&model, body);
        for (range, load) in program::loads(&model, self.resolver, &dead) {
            self.load(source, range, &load, origin)?;
        }
        for (stmt, in_function) in program::runtime_imports(body, &dead) {
            let deferred = deferred || in_function;
            for (imported, _) in self.candidates(source, stmt) {
                if self.queues(&imported, deferred, self.origins[origin].doctest) {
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
        Ok(())
    }
}

// Report whether the file `name` may be a compiled extension module
// `stem`, whatever release or platform it is for.
fn compiled(name: &str, stem: &str) -> bool {
    let extension = Path::new(name).extension().and_then(OsStr::to_str);
    matches!(extension, Some("so" | "pyd")) && name.split('.').next() == Some(stem)
}

// Distributions list copies of their licenses below `ferropy-licenses/`.
fn bundled_name(location: Location, name: String) -> (Location, String) {
    match name.strip_prefix("ferropy-licenses/") {
        Some(license) => (Location::Licenses, license.to_owned()),
        None => (location, name),
    }
}

fn archive_name(path: &SystemPath, root: &SystemPath) -> Result<String> {
    Ok(path
        .strip_prefix(root)
        .context("an installed module lies outside its search path")?
        .as_str()
        .replace('\\', "/"))
}

fn module_name(name: &str) -> Option<ModuleName> {
    let module = name.strip_suffix(".py")?;
    let module = module.strip_suffix("/__init__").unwrap_or(module);
    ModuleName::new(&module.replace('/', "."))
}
