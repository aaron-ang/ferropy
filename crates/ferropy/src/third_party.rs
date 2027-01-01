//! Find the installed packages a fallback program imports, and the files the
//! archive needs from them.
//!
//! Each import of the program's modules, and of the installed modules they
//! reach in turn, resolves to what the interpreter finds first on
//! `sys.path`: source, a compiled extension module, or bytecode or a
//! module in an archive, which the binary cannot run. The archive holds
//! each reached file and the distribution that records it: its other
//! files, such as package data, shared libraries, its `.dist-info` and its
//! licenses. Each reached extension module must load in the embedded
//! interpreter with the libraries the archive holds.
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
mod search;
mod source;
mod wheel;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::PathBuf,
    slice,
};

use anyhow::Result;
use ruff_db::{
    files::File,
    system::{SystemPath, SystemPathBuf},
};
use ty_module_resolver::{
    Db, ImportingFile, Module, ModuleName, ModuleResolveMode, ResolverEnvironment, SearchPath,
};
use ty_python_semantic::SemanticModel;

use crate::program;

pub(crate) use self::{native::Target, record::without_local_paths, search::installed};
pub(crate) use wheel::{check as check_wheel, resources as wheel_resources};

const EMBEDDED: &str = "in a program that runs in the embedded interpreter";

/// What the program's imports need besides its own modules.
pub(crate) struct Installed {
    /// The files of installed distributions, with their archive names. A
    /// name ending in a slash is a directory.
    pub(crate) files: Vec<(PathBuf, String)>,
    /// The top-level names of the standard library modules they reach.
    pub(crate) standard_library: BTreeSet<String>,
    /// What the archive may lack, as messages.
    pub(crate) warnings: Vec<String>,
}

/// Modules available in a specific build of `CPython`.
pub(crate) struct StandardLibrary {
    /// The directory of Python sources.
    pub(crate) root: SystemPathBuf,
    /// Built-in and dynamically loaded extension modules.
    pub(crate) extensions: HashSet<String>,
}

/// Resolve a runtime import from the program's own directory.
pub(crate) fn local<'db>(
    db: &'db dyn ty_python_semantic::Db,
    root: &SystemPath,
    file: File,
    name: &ModuleName,
) -> Option<Module<'db>> {
    let resolver = db.program_file(file).program(db).resolver_environment(db);
    resolve(db, resolver, root, file, name).filter(|module| {
        module
            .search_path(db)
            .is_some_and(SearchPath::is_first_party)
    })
}

/// Return the program's own modules that a call in `file` that loads `load`
/// can load, as [`local`] resolves them.
///
/// # Errors
///
/// Returns an error if a directory cannot be read.
pub(crate) fn local_loads(
    db: &dyn ty_python_semantic::Db,
    root: &SystemPath,
    file: File,
    load: &program::Load,
) -> Result<Vec<(ModuleName, File)>> {
    let (loaded, searched) = match load {
        program::Load::Modules(names) => (names.as_slice(), None),
        program::Load::Submodules(name) | program::Load::Submodule(name) => {
            (slice::from_ref(name), Some(name))
        }
        program::Load::UnknownPackage(_) | program::Load::UnknownModule => return Ok(Vec::new()),
    };
    let mut names: Vec<_> = loaded.iter().flat_map(ModuleName::ancestors).collect();
    names.reverse();
    if let Some(name) = searched
        && let Some(package) = local(db, root, file, name)
    {
        for directory in package
            .package_directories(db, ModuleResolveMode::Runtime)
            .unwrap_or_default()
        {
            names.extend(disk::submodules(directory.as_std_path(), name)?);
        }
    }
    Ok(names
        .into_iter()
        .filter_map(|name| {
            let file = local(db, root, file, &name)?.file(db)?;
            Some((name, file))
        })
        .collect())
}

/// Report whether a file of the program shadows the module `name` that an
/// import in `model`'s file names, which ty reserves for its own stub.
pub(crate) fn shadowed(model: &SemanticModel, name: &str) -> bool {
    let (db, file) = (model.db(), model.file());
    ModuleName::new(name)
        .is_some_and(|name| local(db, db.project_root(file), file, &name).is_some())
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

fn top(name: &str) -> &str {
    name.split(['.', '/']).next().unwrap_or(name)
}
