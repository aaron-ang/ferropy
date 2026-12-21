use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsStr,
    mem,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use ruff_db::{
    files::File,
    system::{SystemPath, SystemPathBuf},
};
use ty_module_resolver::{ModuleName, ModuleResolveMode};

use super::super::{EMBEDDED, disk, resolve};
use super::super::{native::Extension, record::Index};
use super::{Absent, Import, Search, compiled, module_name};

impl Search<'_> {
    // No source may mean a native extension, an unsupported installation,
    // or an attribute imported with from rather than a missing module.
    pub(super) fn absent(&self, file: File, name: &ModuleName) -> Result<Option<Absent>> {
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

    // Namespace packages may contribute portions from multiple search paths.
    pub(super) fn directories(
        &self,
        file: File,
        name: &ModuleName,
    ) -> Vec<(SystemPathBuf, SystemPathBuf)> {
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
    pub(super) fn namespace(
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
    pub(super) fn beside(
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
    pub(super) fn provide(&mut self, absent: Absent, origin: usize, what: &str, deferred: bool) {
        match absent {
            Absent::Extension(path, archived, root) => {
                self.reach(path.clone(), archived.clone(), &root, origin);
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
    pub(super) fn native(&mut self, index: &Index, entry: File) -> Result<()> {
        let syntax = mem::take(&mut self.syntax);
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
        }
        while let Some(import) = self.queue.pop_front() {
            self.visit(&import)?;
        }
        self.rejected.truncate(rejected);
        self.unknown.truncate(unknown);
        self.syntax = syntax;
        Ok(())
    }

    // Reject each reached extension module that cannot load from the
    // archive's `files`, as the interpreter's platform, its C API and the
    // libraries the archive holds tell, unless only imports in functions
    // lead to it. The modules that `native` adds by walking a distribution
    // are not checked, since no import is known to reach them.
    pub(super) fn check(&mut self, files: &BTreeMap<String, PathBuf>) -> Result<()> {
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
        let Some(&entry) = self.program.keys().next() else {
            return Ok(false);
        };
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
            let source = resolve(self.db, self.resolver, self.root, entry, &module_name).and_then(
                |module| {
                    Some((
                        module.file(self.db)?.path(self.db).as_system_path()?,
                        module.search_path(self.db)?.as_system_path()?,
                    ))
                },
            );
            let extension = match source {
                Some((path, root)) => self.beside(entry, &module_name, path, root)?,
                None => self.absent(entry, &module_name)?,
            };
            let winner = match &extension {
                Some(Absent::Extension(_, _, root)) => Some(root.as_std_path()),
                Some(Absent::Needs(_)) => None,
                None => source.map(|(_, root)| root.as_std_path()),
            };
            if let Some(winner) = winner
                && let Ok(root) = dunce::canonicalize(winner)
                && root != index.root(owner)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Keep ty's resolved file when distributions record conflicting archive paths.
    pub(super) fn files(&self, index: &Index) -> Result<BTreeMap<String, PathBuf>> {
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
                if !self.shadowed(index, owner, &name)? {
                    files.entry(name).or_insert(path);
                }
            }
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests;
