use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsStr,
    mem,
    path::{Path, PathBuf},
};

use anyhow::{Result, anyhow};
use ruff_db::{
    files::File,
    system::{SystemPath, SystemPathBuf},
};
use ty_module_resolver::ModuleName;

use super::super::{EMBEDDED, Target, disk};
use super::super::{native::Extension, record::Index};
use super::{Import, Search, archive_name, compiled, locate::Found, module_name};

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
                self.reach(path.clone(), archived.clone(), &root, origin);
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
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Keep the file that an import resolved to when distributions record
    // conflicting archive paths.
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
