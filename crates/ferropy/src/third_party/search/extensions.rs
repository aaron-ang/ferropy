use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsStr,
    mem,
    path::{Path, PathBuf},
};

use anyhow::{Result, anyhow};
use pep508_rs::ExtraName;
use ruff_db::{
    files::File,
    system::{SystemPath, SystemPathBuf},
};
use ty_module_resolver::ModuleName;

use super::super::{EMBEDDED, Target, disk};
use super::super::{native::Extension, record::Index};
use super::{
    Import, Location, Search, archive_name, bundled_name, compiled,
    locate::{Found, Place},
    module_name,
};

impl Search<'_> {
    // Reach the extension module that provides a module, or reject what
    // the interpreter cannot run, for the import of `name` from `origin`,
    // unless only imports in functions lead to it.
    pub(super) fn provide(
        &mut self,
        found: Found,
        name: &ModuleName,
        origin: usize,
        deferred: bool,
    ) -> Result<()> {
        let needed = match found {
            Found::Extension {
                extension: Extension::Loads(path),
                root,
            } => {
                let path = SystemPathBuf::from_path_buf(path)
                    .map_err(|path| anyhow!("{} is not valid UTF-8", path.display()))?;
                let archived = archive_name(&path, &root)?;
                self.reach(path.clone(), archived.clone(), &root, origin)?;
                self.extensions
                    .push((path, archived, root, origin, deferred));
                return Ok(());
            }
            Found::Extension {
                extension: Extension::Refused(reason),
                ..
            } => reason,
            Found::Bytecode { .. } => {
                format!("the module `{name}` that is installed only as bytecode")
            }
            Found::Archive(archive) => format!(
                "the module `{name}` that is installed in the archive `{}`",
                archive.path.display()
            ),
            Found::Foreign(file) => format!(
                "`{file}`, a compiled extension module for another Python release or platform"
            ),
            Found::Source { .. } | Found::Namespace(_) => return Ok(()),
        };
        if !deferred {
            let what = self.origins[origin].what();
            self.rejected
                .push((origin, format!("{what}, which needs {needed}, {EMBEDDED}")));
        }
        Ok(())
    }

    // The extension module `stem` that the interpreter loads from
    // `directory`. Only a directory with a file that may be one needs the
    // interpreter's description.
    pub(super) fn extension(
        &self,
        directory: &SystemPath,
        stem: &str,
    ) -> Result<Option<Extension>> {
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
        self.interpreter()?.find(directory, stem)
    }

    pub(super) fn interpreter(&self) -> Result<&Target> {
        if let Some(target) = self.described.get() {
            return Ok(target);
        }
        let target = (self.target)()?;
        Ok(self.described.get_or_init(|| target))
    }

    // Walk every module of the distributions whose extension modules the
    // program's imports reach, as imports in `entry` resolve, since
    // compiled code imports modules that no source names. Such modules may
    // import what the environment or the binary lacks, as optional imports
    // do, so this walk rejects no import, checks no extension module and warns
    // only of requirements that are not installed. A file that cannot be read
    // still fails the build, as anywhere in the environment.
    pub(super) fn native(&mut self, index: &Index, entry: File) -> Result<()> {
        let syntax = mem::take(&mut self.syntax);
        self.imported = self.extensions.len();
        let (rejected, unknown) = (self.rejected.len(), self.unknown.len());
        let warnings = self.warnings.len();
        let owners: BTreeMap<_, _> = self
            .extensions
            .iter()
            .filter_map(|(path, _, _, origin, _)| {
                let owner = index.owner(&dunce::canonicalize(path).ok()?)?;
                Some((owner, *origin))
            })
            .collect();
        for (&owner, &origin) in &owners {
            self.modules(index, owner, entry, origin)?;
        }
        self.drain()?;
        let missing = self.requirements(index, entry)?;
        self.warnings.truncate(warnings);
        self.warnings.extend(missing);
        self.rejected.truncate(rejected);
        self.unknown.truncate(unknown);
        self.syntax = syntax;
        Ok(())
    }

    // Queue every module in the source of distribution `owner`.
    fn modules(&mut self, index: &Index, owner: usize, entry: File, origin: usize) -> Result<()> {
        for (_, name) in index.files(owner)? {
            if let Some(module) = module_name(&name)
                && self.queues(&module, true, self.origins[origin].doctest)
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
        Ok(())
    }

    // Take the distributions that each reached one with an extension module
    // requires, which its compiled code may import. One that only an extra
    // requires stays out unless a requirement asks for the extra. What source
    // alone requires, its imports reach. Returns a warning for each
    // requirement that it cannot take.
    fn requirements(&mut self, index: &Index, entry: File) -> Result<BTreeSet<String>> {
        let mut warnings = BTreeSet::new();
        let mut followed = HashSet::new();
        let mut pending: Vec<(usize, Vec<ExtraName>, usize)> = Vec::new();
        let mut reached = 0;
        loop {
            for (path, _, origin) in &self.reached[reached..] {
                if let Some(owner) = index.owner(&dunce::canonicalize(path)?)
                    && index.compiled(owner)
                {
                    pending.push((owner, Vec::new(), *origin));
                }
            }
            reached = self.reached.len();
            let Some((owner, extras, origin)) = pending.pop() else {
                break;
            };
            if !followed.insert((owner, extras.clone())) {
                continue;
            }
            let project = index.project(owner);
            for requirement in index.requirements(owner)? {
                let missing = match requirement {
                    Ok(requirement) => {
                        let markers = &self.interpreter()?.markers;
                        if !requirement.evaluate_markers(markers, &extras) {
                            continue;
                        }
                        let name = &requirement.name;
                        if let Some(required) = index.find(name) {
                            if self.required.insert(required) {
                                self.modules(index, required, entry, origin)?;
                            }
                            if index.compiled(required) {
                                pending.push((required, requirement.extras, origin));
                            }
                            if index.recorded(required) {
                                continue;
                            }
                            format!("requires `{name}`, which has no `RECORD` of its files")
                        } else {
                            format!("requires `{name}`, which is not installed")
                        }
                    }
                    Err(text) => format!("has the invalid requirement `{text}`"),
                };
                warnings.insert(format!(
                    "the installed package `{project}` has compiled modules and {missing}, so the \
                     binary may lack modules"
                ));
            }
            self.drain()?;
        }
        for (path, name, root, _, _) in &self.extensions {
            if root.as_path() != self.root && index.owner(&dunce::canonicalize(path)?).is_none() {
                warnings.insert(format!(
                    "no installed package lists the compiled module `{name}` in its `RECORD`, so \
                     the binary may lack modules that it imports"
                ));
            }
        }
        Ok(warnings)
    }

    // Reject each reached extension module that cannot load from the
    // archive's `files`, as the interpreter's platform, its C API and the
    // libraries the archive holds tell, unless only imports in functions
    // lead to it. The modules that `native` adds by walking a distribution
    // are not checked, since no import is known to reach them.
    pub(super) fn check(&mut self, files: &BTreeMap<(Location, String), PathBuf>) -> Result<()> {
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

    fn shadowed(&self, index: &Index, owner: usize, name: &str) -> Result<bool> {
        let mut parts: Vec<_> = name.split('/').collect();
        let Some(filename) = parts.pop() else {
            return Ok(false);
        };
        if matches!(
            Path::new(filename).extension().and_then(OsStr::to_str),
            Some("py" | "so" | "pyd")
        ) {
            let stem = filename.split('.').next().unwrap_or_default();
            if stem != "__init__" {
                parts.push(stem);
            }
        }
        for length in 1..=parts.len() {
            let Some(module_name) = ModuleName::new(&parts[..length].join(".")) else {
                break;
            };
            let found = self.locate(&module_name)?;
            if matches!(found, Some(Found::Archive(_))) {
                return Ok(true);
            }
            let winner = found.as_ref().and_then(Found::root);
            if let Some(winner) = winner
                && let Ok(root) = dunce::canonicalize(winner.as_std_path())
                && root != index.root(owner)
                && !self.spans(&module_name, found.as_ref(), index.root(owner))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Whether the package `name`, which `found` provides, extends its
    // `__path__` over the entry `root` of `sys.path`.
    fn spans(&self, name: &ModuleName, found: Option<&Found>, root: &Path) -> bool {
        let Some(Found::Source { path, .. }) = found else {
            return false;
        };
        self.portions(name, path).iter().any(|portion| {
            matches!(portion, Place::Directory { root: entry, .. }
                if dunce::canonicalize(entry).is_ok_and(|entry| entry == root))
        })
    }

    // Keep the file that an import resolved to when distributions record
    // conflicting archive paths.
    pub(super) fn files(&self, index: &Index) -> Result<BTreeMap<(Location, String), PathBuf>> {
        let mut files = BTreeMap::new();
        let mut owners = self.required.clone();
        for (path, name, _) in &self.reached {
            files.insert(name.clone(), path.clone().into_std_path_buf());
            if let Ok(canonical) = dunce::canonicalize(path)
                && let Some(owner) = index.owner(&canonical)
            {
                owners.insert(owner);
            }
        }
        for owner in owners {
            let location = self.location(index.root(owner))?;
            for (path, name) in index.files(owner)? {
                if !self.shadowed(index, owner, &name)? {
                    files.entry(bundled_name(location, name)).or_insert(path);
                }
            }
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests;
