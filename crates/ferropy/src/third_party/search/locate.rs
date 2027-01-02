//! Find what the interpreter runs for an import, which ty does not tell:
//! ty sees only Python source, but an extension module, bytecode or an
//! archive in an earlier entry of `sys.path` comes first.

use std::rc::Rc;

use anyhow::{Result, anyhow};
use ruff_db::{
    files,
    system::{SystemPath, SystemPathBuf},
};
use ty_module_resolver::{ModuleName, ModuleResolveMode};

use super::super::{
    archive::{self, Archive, Entry},
    disk,
    native::Extension,
};
use super::{Search, compiled};

/// Where an import looks for a module: an entry of `sys.path`, or a
/// portion of the package that holds the module.
#[derive(Clone)]
pub(super) enum Place {
    Directory {
        path: SystemPathBuf,
        /// The entry of `sys.path` that holds the directory.
        root: SystemPathBuf,
    },
    Archive {
        archive: Rc<Archive>,
        /// The directory in the archive, empty or ending in a slash.
        prefix: String,
    },
}

/// What an import finds.
#[derive(Clone)]
pub(super) enum Found {
    Source {
        path: SystemPathBuf,
        root: SystemPathBuf,
    },
    Extension {
        extension: Extension,
        root: SystemPathBuf,
    },
    Bytecode {
        root: SystemPathBuf,
    },
    Archive(Rc<Archive>),
    /// A namespace package, with its portions.
    Namespace(Vec<Place>),
    /// Nothing but the named extension module for another release or
    /// platform, which the interpreter passes over.
    Foreign(String),
}

impl Found {
    /// The entry of `sys.path` that provides the module, if a directory
    /// does.
    pub(super) fn root(&self) -> Option<&SystemPath> {
        match self {
            Self::Source { root, .. } | Self::Extension { root, .. } | Self::Bytecode { root } => {
                Some(root)
            }
            Self::Archive(_) | Self::Namespace(_) | Self::Foreign(_) => None,
        }
    }
}

/// The entries of `sys.path` in order: `directories`, which ty lists
/// without archives, and the archives that the `.pth` files in `sites`
/// name, each after the entries that come before it there.
///
/// # Errors
///
/// Returns an error if a `.pth` file or an archive cannot be read.
pub(super) fn path<'a>(
    directories: impl Iterator<Item = &'a SystemPath>,
    sites: &[SystemPathBuf],
) -> Result<Vec<Place>> {
    let mut places: Vec<_> = directories
        .map(|path| Place::Directory {
            path: path.to_path_buf(),
            root: path.to_path_buf(),
        })
        .collect();
    // `site` appends, so no archive comes before an entry of an earlier site.
    let mut next = 0;
    for site in sites {
        for entry in archive::entries(site.as_std_path())? {
            match entry {
                Entry::Directory(directory) => {
                    let directory = dunce::canonicalize(&directory).unwrap_or(directory);
                    let listed = places.iter().position(|place| {
                        matches!(place, Place::Directory { path, .. }
                            if dunce::canonicalize(path).is_ok_and(|path| path == directory))
                    });
                    // An entry that an earlier one repeats keeps its place.
                    if let Some(index) = listed {
                        next = next.max(index + 1);
                    }
                }
                Entry::Archive(archive) => {
                    let archive = Place::Archive {
                        archive: Rc::new(archive),
                        prefix: String::new(),
                    };
                    places.insert(next, archive);
                    next += 1;
                }
            }
        }
    }
    Ok(places)
}

impl Search<'_> {
    /// Find the module `name` as the interpreter does, in the first place
    /// that has more of it than a portion of a namespace package.
    pub(super) fn locate(&self, name: &ModuleName) -> Result<Option<Found>> {
        if let Some(found) = self.located.borrow().get(name) {
            return Ok(found.clone());
        }
        let found = self.find(name)?;
        self.located
            .borrow_mut()
            .insert(name.clone(), found.clone());
        Ok(found)
    }

    fn find(&self, name: &ModuleName) -> Result<Option<Found>> {
        let stem = name.last_component();
        let mut portions = Vec::new();
        let mut foreign = None;
        for place in self.places(name)? {
            let (directory, root) = match place {
                Place::Directory { path, root } => (path, root),
                Place::Archive { archive, prefix } => {
                    let path = format!("{prefix}{stem}");
                    if archive.holds(&path) {
                        return Ok(Some(Found::Archive(archive)));
                    }
                    if archive.is_dir(&path, self.minor) {
                        let prefix = format!("{path}/");
                        portions.push(Place::Archive { archive, prefix });
                    }
                    continue;
                }
            };
            if !self.compiles(&directory, stem)
                && let Some(extension) = self.extension(&directory, stem)?
            {
                return Ok(Some(Found::Extension { extension, root }));
            }
            let names = disk::names(directory.as_std_path())?;
            let package = directory.join(stem);
            let nested = names.iter().any(|name| name == stem);
            let inside = if nested {
                disk::names(package.as_std_path())?
            } else {
                Vec::new()
            };
            // The order of CPython's `FileFinder`: a package before a
            // module, and source before bytecode.
            for (directory, names, stem) in
                [(&package, &inside, "__init__"), (&directory, &names, stem)]
            {
                let has = |file: &String| -> Result<bool> {
                    Ok(names.contains(file) && disk::is_file(directory.join(file).as_std_path())?)
                };
                let source = format!("{stem}.py");
                if has(&source)? {
                    let path = directory.join(source);
                    return Ok(Some(Found::Source { path, root }));
                }
                if has(&format!("{stem}.pyc"))? {
                    return Ok(Some(Found::Bytecode { root }));
                }
            }
            if foreign.is_none() {
                foreign = names.into_iter().find(|name| compiled(name, stem));
            }
            if nested && disk::is_dir(package.as_std_path())? {
                let path = package;
                portions.push(Place::Directory { path, root });
            }
        }
        Ok(if portions.is_empty() {
            foreign.map(Found::Foreign)
        } else {
            Some(Found::Namespace(portions))
        })
    }

    // Whether the program's own source provides `stem` in `directory`. The
    // binary runs that source even beside an extension module built from it.
    fn compiles(&self, directory: &SystemPath, stem: &str) -> bool {
        [format!("{stem}/__init__.py"), format!("{stem}.py")]
            .iter()
            .filter_map(|name| files::system_path_to_file(self.db, directory.join(name)).ok())
            .any(|file| self.program.contains_key(&file))
    }

    /// The modules below the package `name`, in every directory it spans.
    pub(super) fn submodules(&self, name: &ModuleName) -> Result<Vec<ModuleName>> {
        let Some(inside) = ModuleName::new("__init__") else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for place in self.places(&name.join(&inside))? {
            if let Place::Directory { path, .. } = place {
                found.extend(disk::submodules(path.as_std_path(), name)?);
            }
        }
        Ok(found)
    }

    fn places(&self, name: &ModuleName) -> Result<Vec<Place>> {
        let Some(parent) = name.parent() else {
            return Ok(self.path.clone());
        };
        let package = |path: &SystemPath, root: &SystemPathBuf| {
            path.file_name()
                .is_some_and(|name| name.starts_with("__init__."))
                .then(|| path.parent())
                .flatten()
                .map(|path| Place::Directory {
                    path: path.to_path_buf(),
                    root: root.clone(),
                })
        };
        Ok(match self.locate(&parent)? {
            Some(Found::Namespace(portions)) => portions,
            Some(Found::Source { path, root }) => {
                let portions = self.portions(&parent, &path);
                if portions.is_empty() {
                    package(&path, &root).into_iter().collect()
                } else {
                    portions
                }
            }
            Some(Found::Extension {
                extension: Extension::Loads(path),
                root,
            }) => {
                let path = SystemPathBuf::from_path_buf(path)
                    .map_err(|path| anyhow!("{} is not valid UTF-8", path.display()))?;
                package(&path, &root).into_iter().collect()
            }
            _ => Vec::new(),
        })
    }

    // The directories of the package `name`, whose `__init__` is `path` and
    // may extend `__path__` over several entries of `sys.path`, as `pkgutil`
    // and `pkg_resources` do and as ty recognizes.
    pub(super) fn portions(&self, name: &ModuleName, path: &SystemPath) -> Vec<Place> {
        let directories =
            ty_module_resolver::resolve_real_module_confident(self.db, self.resolver, name)
                .filter(|module| {
                    module
                        .file(self.db)
                        .and_then(|file| file.path(self.db).as_system_path())
                        == Some(path)
                })
                .and_then(|module| module.package_directories(self.db, ModuleResolveMode::Runtime))
                .unwrap_or_default();
        directories
            .into_iter()
            .filter_map(|path| {
                let root = path
                    .ancestors()
                    .nth(name.components().count())?
                    .to_path_buf();
                Some(Place::Directory { path, root })
            })
            .collect()
    }
}
