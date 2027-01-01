//! Read an environment's files. A missing path is absent; any other
//! failure is an error.

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, ErrorKind},
    path::Path,
};

use anyhow::{Context, Result};
use ty_module_resolver::ModuleName;
use walkdir::WalkDir;

pub(super) fn is_dir(path: &Path) -> Result<bool> {
    let metadata = absent(fs::metadata(path), path)?;
    Ok(metadata.is_some_and(|metadata| metadata.is_dir()))
}

pub(super) fn is_file(path: &Path) -> Result<bool> {
    let metadata = absent(fs::metadata(path), path)?;
    Ok(metadata.is_some_and(|metadata| metadata.is_file()))
}

/// The sorted names in the directory `path` that are UTF-8, as module
/// names are.
pub(super) fn names(path: &Path) -> Result<Vec<String>> {
    let Some(entries) = absent(fs::read_dir(path), path)? else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read {}", path.display()))?;
        names.extend(entry.file_name().into_string());
    }
    names.sort();
    Ok(names)
}

/// The files in the directory `name` of `root` and those below it, by their
/// paths from `root` with `/` between the parts.
pub(super) fn files(root: &Path, name: &str) -> Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in WalkDir::new(root.join(name)).sort_by_file_name() {
        let entry = entry.with_context(|| format!("cannot read {}", root.join(name).display()))?;
        if entry.file_type().is_file()
            && let Some(path) = entry.path().strip_prefix(root)?.to_str()
        {
            files.push(path.replace('\\', "/"));
        }
    }
    Ok(files)
}

/// The names of the modules below the directory `path` of the package
/// `package`, as `pkgutil.walk_packages` lists them.
pub(super) fn submodules(path: &Path, package: &ModuleName) -> Result<Vec<ModuleName>> {
    let mut found = Vec::new();
    for name in names(path)? {
        let inside = path.join(&name);
        let stem = name.split('.').next().unwrap_or_default();
        let module = matches!(
            Path::new(&name).extension().and_then(OsStr::to_str),
            Some("py" | "so" | "pyd")
        );
        let nested = !module
            && is_dir(&inside)?
            && names(&inside)?
                .iter()
                .any(|name| name.starts_with("__init__."));
        if stem == "__init__" || !(module || nested) {
            continue;
        }
        let Some(name) = ModuleName::new(if nested { &name } else { stem }) else {
            continue;
        };
        let name = package.join(&name);
        if nested {
            found.extend(submodules(&inside, &name)?);
        }
        found.push(name);
    }
    Ok(found)
}

pub(super) fn open(path: &Path) -> Result<Option<File>> {
    absent(File::open(path), path)
}

pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    absent(fs::read(path), path)
}

pub(super) fn text(path: &Path) -> Result<Option<String>> {
    Ok(read(path)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

/// Report whether `relative` names a file below `root` through directories
/// alone, with no link that can lead outside it.
pub(super) fn is_plain(root: &Path, relative: &Path) -> Result<bool> {
    let mut path = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let Some(metadata) = absent(fs::symlink_metadata(&path), &path)? else {
            return Ok(false);
        };
        let last = parts.peek().is_none();
        if !(if last {
            metadata.is_file()
        } else {
            metadata.is_dir()
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn absent<T>(result: io::Result<T>, path: &Path) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

#[cfg(all(test, unix))]
mod tests;
