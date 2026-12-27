//! Find the shared libraries of `CPython` builds without a static libpython,
//! such as Windows'. libpython and the C runtime go beside the binary, which
//! loads them before any code runs. Extension modules and the libraries they
//! load unpack with the archive into `DLLs`, where `CPython` looks for them.

use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use object::{File, Object as _};
use serde_json::Value;

use super::{bundle::MISSING, tk};
use crate::build;

/// A file the binary loads.
pub(super) struct Library {
    source: PathBuf,
    /// The path relative to the binary's directory.
    pub(super) path: PathBuf,
}

/// Return the libraries that binaries linking the `CPython` build in
/// `python`, described by its `metadata`, load from their directory: none
/// for a static build. A DLL of the stable ABI, such as `python3.dll`, goes
/// there too when a DLL among the archived `files` imports it.
///
/// # Errors
///
/// Returns an error if a directory of the build or an archived DLL cannot
/// be read.
pub(super) fn list(
    python: &Path,
    metadata: &Value,
    files: &[(PathBuf, String)],
) -> Result<Vec<Library>> {
    let Some(shared) = shared(python, metadata)? else {
        return Ok(Vec::new());
    };
    let (mut sources, stable) = runtime(&shared)?;
    sources.push(shared);
    if !stable.is_empty() {
        let imported = imported(files)?;
        sources.extend(stable.into_iter().filter(|path| {
            imported.contains(&path.file_name().unwrap_or_default().to_ascii_lowercase())
        }));
    }
    let mut libraries: Vec<_> = sources
        .into_iter()
        .map(|source| Library {
            path: PathBuf::from(source.file_name().unwrap_or_default()),
            source,
        })
        .collect();
    libraries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(libraries)
}

/// Return the libraries beside the binary that extension modules can
/// import from: those [`list`] returns, and the DLLs of the stable ABI,
/// which forward to libpython. None for a static build.
///
/// # Errors
///
/// Returns an error if a directory of the build cannot be read.
pub(super) fn beside(python: &Path, metadata: &Value) -> Result<Vec<PathBuf>> {
    let Some(shared) = shared(python, metadata)? else {
        return Ok(Vec::new());
    };
    let (mut paths, stable) = runtime(&shared)?;
    paths.push(shared);
    paths.extend(stable);
    Ok(paths)
}

// The C runtime beside the libpython `shared`, which PYTHON.json names only
// by its version, and the DLLs of the stable ABI there: the other
// `python3*.dll` files.
fn runtime(shared: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let install = shared.parent().context("libpython has no directory")?;
    let (mut runtime, mut stable) = (Vec::new(), Vec::new());
    for entry in
        fs::read_dir(install).with_context(|| format!("cannot read {}", install.display()))?
    {
        let path = entry?.path();
        let is_dll = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("dll"));
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        if is_dll && stem.starts_with("vcruntime") {
            runtime.push(path);
        } else if is_dll && stem.starts_with("python3") && path.file_name() != shared.file_name() {
            stable.push(path);
        }
    }
    runtime.sort();
    stable.sort();
    Ok((runtime, stable))
}

// The lowercase names of the DLLs that the extension modules and DLLs
// among `files` import.
fn imported(files: &[(PathBuf, String)]) -> Result<HashSet<OsString>> {
    let mut names = HashSet::new();
    for (path, _) in files {
        let library = path.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("pyd") || extension.eq_ignore_ascii_case("dll")
        });
        if !library {
            continue;
        }
        let data = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        // A file that only has a DLL's name, as package data can, loads
        // nothing.
        let Ok(file) = File::parse(&*data) else {
            continue;
        };
        for import in file
            .imports()
            .with_context(|| format!("cannot read {} as a DLL", path.display()))?
        {
            let import = import.with_context(|| format!("cannot read {}", path.display()))?;
            names.insert(OsString::from(
                String::from_utf8_lossy(import.library()).to_lowercase(),
            ));
        }
    }
    Ok(names)
}

/// Return the extension modules of the `CPython` build in `python`, and the
/// libraries they load, with their names in the archive, but for those of
/// Tk: none for a static build.
pub(super) fn extensions(python: &Path, metadata: &Value) -> Result<Vec<(PathBuf, String)>> {
    if shared(python, metadata)?.is_none() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    let mut add = |source: PathBuf| {
        let name = format!(
            "DLLs/{}",
            source.file_name().unwrap_or_default().to_string_lossy()
        );
        if !files.iter().any(|(_, known)| *known == name) {
            files.push((source, name));
        }
    };
    let mut extensions: Vec<_> = metadata["build_info"]["extensions"]
        .as_object()
        .context("PYTHON.json lists no extension modules")?
        .iter()
        .collect();
    extensions.sort_by_key(|(name, _)| *name);
    for (name, variants) in extensions {
        let extension = &variants[0];
        let left_out = MISSING.contains(&name.as_str()) || tk::PACKAGES.contains(&name.as_str());
        if left_out || extension["in_core"].as_bool() == Some(true) {
            continue;
        }
        if let Some(module) = extension["shared_lib"].as_str() {
            add(python.join(module));
        }
        for link in extension["links"].as_array().into_iter().flatten() {
            if let Some(library) = link["path_dynamic"].as_str() {
                add(python.join(library));
            }
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(files)
}

fn shared(python: &Path, metadata: &Value) -> Result<Option<PathBuf>> {
    let core = &metadata["build_info"]["core"];
    if core["static_lib"].is_string() {
        return Ok(None);
    }
    let library = core["shared_lib"]
        .as_str()
        .context("PYTHON.json names no libpython")?;
    Ok(Some(python.join(library)))
}

/// Copy each library into `dir`.
pub(super) fn place(libraries: &[Library], dir: &Path) -> Result<()> {
    for library in libraries {
        copy(&library.source, dir, &library.path)?;
    }
    Ok(())
}

/// Copy the files at `paths`, relative to `from`, to the same paths under
/// `to`.
pub(in crate::build) fn copy_all(paths: &[PathBuf], from: &Path, to: &Path) -> Result<()> {
    for path in paths {
        copy(&from.join(path), to, path)?;
    }
    Ok(())
}

// Copy `source` to `path` under `dir`. A running program keeps its
// libraries open, and Windows refuses to replace them, so an identical copy
// stays.
fn copy(source: &Path, dir: &Path, path: &Path) -> Result<()> {
    let destination = dir.join(path);
    if same(source, &destination) {
        return Ok(());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    build::replace::copy(source, &destination).with_context(|| {
        format!(
            "cannot copy {} to {}",
            source.display(),
            destination.display()
        )
    })
}

fn same(a: &Path, b: &Path) -> bool {
    let length = |path: &Path| fs::metadata(path).map(|metadata| metadata.len()).ok();
    length(a).is_some_and(|size| length(b) == Some(size))
        && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests;
