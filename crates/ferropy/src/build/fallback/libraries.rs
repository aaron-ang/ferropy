//! Find the shared libraries of `CPython` builds without a static libpython,
//! such as Windows'. libpython and the C runtime go beside the binary, which
//! loads them before any code runs. Extension modules and the libraries they
//! load unpack with the archive into `DLLs`, where `CPython` looks for them.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde_json::Value;

use super::bundle::MISSING;
use crate::build;

/// A file the binary loads.
pub(super) struct Library {
    source: PathBuf,
    /// The path relative to the binary's directory.
    pub(super) path: PathBuf,
}

/// Return the libraries that binaries linking the `CPython` build in
/// `python`, described by its `metadata`, load from their directory: none
/// for a static build.
pub(super) fn list(python: &Path, metadata: &Value) -> Result<Vec<Library>> {
    let Some(shared) = shared(python, metadata)? else {
        return Ok(Vec::new());
    };
    // PYTHON.json names the C runtime only by its version.
    let install = shared.parent().context("libpython has no directory")?;
    let mut sources = Vec::new();
    for entry in
        fs::read_dir(install).with_context(|| format!("cannot read {}", install.display()))?
    {
        let path = entry?.path();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        if stem.to_lowercase().starts_with("vcruntime")
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("dll"))
        {
            sources.push(path);
        }
    }
    sources.push(shared);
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
/// import from: those [`list`] returns, and the stable ABI's `python3.dll`,
/// which forwards to libpython where the build has it. None for a static
/// build.
pub(super) fn beside(python: &Path, metadata: &Value) -> Result<Vec<PathBuf>> {
    let Some(shared) = shared(python, metadata)? else {
        return Ok(Vec::new());
    };
    let mut paths: Vec<_> = list(python, metadata)?
        .into_iter()
        .map(|library| library.source)
        .collect();
    let stable = shared.with_file_name("python3.dll");
    if stable.is_file() {
        paths.push(stable);
    }
    Ok(paths)
}

/// Return the extension modules of the `CPython` build in `python`, and the
/// libraries they load, with their names in the archive: none for a static
/// build.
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
        if MISSING.contains(&name.as_str()) || extension["in_core"].as_bool() == Some(true) {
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
mod tests {
    use std::{fs, path::PathBuf};

    use serde_json::json;

    // The layout of python-build-standalone's Windows builds.
    #[test]
    fn splits_a_shared_build_between_the_binary_and_the_archive() {
        let python = tempfile::tempdir().unwrap();
        for file in [
            "install/python314.dll",
            "install/python3.dll",
            "install/vcruntime140.dll",
            "install/vcruntime140_1.dll",
            "install/DLLs/_ssl.pyd",
            "install/DLLs/_hashlib.pyd",
            "install/DLLs/_tkinter.pyd",
            "install/DLLs/libcrypto-3-x64.dll",
            "install/DLLs/libssl-3-x64.dll",
            "install/DLLs/tcl90.dll",
        ] {
            let path = python.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        let crypto =
            json!({"name": "libcrypto-3-x64", "path_dynamic": "install/DLLs/libcrypto-3-x64.dll"});
        let metadata = json!({"build_info": {
            "core": {"shared_lib": "install/python314.dll"},
            "extensions": {
                "_ssl": [{"in_core": false, "shared_lib": "install/DLLs/_ssl.pyd", "links": [
                    {"name": "ws2_32", "system": true},
                    crypto,
                    {"name": "libssl-3-x64", "path_dynamic": "install/DLLs/libssl-3-x64.dll"},
                ]}],
                "_hashlib": [{"in_core": false, "shared_lib": "install/DLLs/_hashlib.pyd", "links": [crypto]}],
                "_tkinter": [{"in_core": false, "shared_lib": "install/DLLs/_tkinter.pyd", "links": [
                    {"name": "tcl90", "path_dynamic": "install/DLLs/tcl90.dll"},
                ]}],
                "_json": [{"in_core": true, "links": []}],
            },
        }});
        let libraries = super::list(python.path(), &metadata).unwrap();
        let paths: Vec<_> = libraries
            .iter()
            .map(|library| library.path.clone())
            .collect();
        let expected: Vec<PathBuf> = ["python314.dll", "vcruntime140.dll", "vcruntime140_1.dll"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(paths, expected);
        let archived: Vec<_> = super::extensions(python.path(), &metadata)
            .unwrap()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        assert_eq!(
            archived,
            [
                "DLLs/_hashlib.pyd",
                "DLLs/_ssl.pyd",
                "DLLs/libcrypto-3-x64.dll",
                "DLLs/libssl-3-x64.dll",
            ]
        );

        let build = tempfile::tempdir().unwrap();
        super::place(&libraries, build.path()).unwrap();
        assert_eq!(
            fs::read_to_string(build.path().join("python314.dll")).unwrap(),
            "install/python314.dll"
        );
    }
}
