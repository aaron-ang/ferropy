//! Place the shared libraries a binary loads from its own directory, for
//! `CPython` builds without a static libpython, such as Windows'.
//!
//! Extension modules and their libraries go in a `python3XY` directory, so
//! binaries for different releases can share a directory.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process,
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
    let core = &metadata["build_info"]["core"];
    if core["static_lib"].is_string() {
        return Ok(Vec::new());
    }
    let shared = python.join(
        core["shared_lib"]
            .as_str()
            .context("PYTHON.json names no libpython")?,
    );
    let directory = PathBuf::from(shared.file_stem().context("libpython has no name")?);
    let mut libraries = Vec::new();
    let mut add = |source: PathBuf, directory: &Path| {
        let path = directory.join(source.file_name().unwrap_or_default());
        if !libraries
            .iter()
            .any(|library: &Library| library.path == path)
        {
            libraries.push(Library { source, path });
        }
    };
    // PYTHON.json names the C runtime only by its version.
    let install = shared.parent().context("libpython has no directory")?;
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
            add(path, Path::new(""));
        }
    }
    add(shared.clone(), Path::new(""));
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
            add(python.join(module), &directory);
        }
        for link in extension["links"].as_array().into_iter().flatten() {
            if let Some(library) = link["path_dynamic"].as_str() {
                add(python.join(library), &directory);
            }
        }
    }
    libraries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(libraries)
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

// Copy `source` to `path` under `dir`, which must exist. A running program
// keeps its libraries open, and Windows refuses to replace them, so an
// identical copy stays. Others are replaced through a rename, so no program
// loads a partial file.
fn copy(source: &Path, dir: &Path, path: &Path) -> Result<()> {
    let destination = dir.join(path);
    if same(source, &destination) {
        return Ok(());
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        let parent = dir.join(parent);
        match fs::create_dir(&parent) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                return Err(error).with_context(|| format!("cannot create {}", parent.display()));
            }
            _ => {}
        }
    }
    let name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let temporary = destination.with_file_name(format!(".{name}.{}.tmp", process::id()));
    fs::copy(source, &temporary)
        .map_err(anyhow::Error::from)
        .and_then(|_| fs::rename(&temporary, &destination).map_err(build::replacing))
        .inspect_err(|_| {
            fs::remove_file(&temporary).ok();
        })
        .with_context(|| {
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

    use super::{copy_all, list, place};

    // The layout of python-build-standalone's Windows builds.
    #[test]
    fn places_a_shared_build_beside_the_binary() {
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
        let libraries = list(python.path(), &metadata).unwrap();
        let paths: Vec<_> = libraries
            .iter()
            .map(|library| library.path.clone())
            .collect();
        let expected: Vec<PathBuf> = [
            "python314/_hashlib.pyd",
            "python314/_ssl.pyd",
            "python314/libcrypto-3-x64.dll",
            "python314/libssl-3-x64.dll",
            "python314.dll",
            "vcruntime140.dll",
            "vcruntime140_1.dll",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(paths, expected);

        let build = tempfile::tempdir().unwrap();
        place(&libraries, build.path()).unwrap();
        let output = tempfile::tempdir().unwrap();
        copy_all(&paths, build.path(), output.path()).unwrap();
        copy_all(&paths, build.path(), output.path()).unwrap();
        assert_eq!(
            fs::read_to_string(output.path().join("python314/_ssl.pyd")).unwrap(),
            "install/DLLs/_ssl.pyd"
        );
    }

    #[test]
    fn leaves_a_missing_directory_missing() {
        let from = tempfile::tempdir().unwrap();
        fs::create_dir(from.path().join("python314")).unwrap();
        fs::write(from.path().join("python314/_ssl.pyd"), "").unwrap();
        let to = tempfile::tempdir().unwrap();
        let missing = to.path().join("missing");
        let paths = [PathBuf::from("python314/_ssl.pyd")];
        assert!(copy_all(&paths, from.path(), &missing).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn places_nothing_for_a_static_build() {
        let metadata = json!({"build_info": {"core": {"static_lib": "libpython3.14.a"}}});
        assert!(list(&PathBuf::new(), &metadata).unwrap().is_empty());
    }
}
