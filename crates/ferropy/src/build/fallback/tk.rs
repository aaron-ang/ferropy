//! Find the libraries and scripts that Tk needs besides its Python packages,
//! which only a program that imports one of those packages gets.

use std::{
    collections::BTreeSet,
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde_json::Value;

/// The extension module that links Tcl and Tk.
const MODULE: &str = "_tkinter";

/// The standard library modules and packages that work only with Tk.
pub(super) const PACKAGES: &[&str] = &[MODULE, "idlelib", "tkinter", "turtle", "turtledemo"];

/// What Tk needs from a `CPython` build.
pub(super) struct Tk {
    /// The extension module and the libraries it loads.
    pub(super) libraries: BTreeSet<PathBuf>,
    /// The directories of Tcl scripts.
    pub(super) scripts: BTreeSet<PathBuf>,
}

/// Find Tk in the `CPython` build in `python`, described by its `metadata`.
///
/// # Errors
///
/// Returns an error if `metadata` names no Tk or the build cannot be read.
pub(super) fn find(python: &Path, metadata: &Value) -> Result<Tk> {
    let extension = &metadata["build_info"]["extensions"][MODULE][0];
    let module = extension["shared_lib"]
        .as_str()
        .with_context(|| format!("PYTHON.json names no `{MODULE}` library"))?;
    let tcl = python.join(
        metadata["tcl_library_path"]
            .as_str()
            .context("PYTHON.json names no `tcl_library_path`")?,
    );
    let links = || extension["links"].as_array().into_iter().flatten();
    let names = || links().filter_map(|link| link["name"].as_str());

    let mut libraries = BTreeSet::from([python.join(module)]);
    libraries.extend(
        links()
            .filter_map(|link| link["path_dynamic"].as_str())
            .map(|path| python.join(path)),
    );
    // On Unix, PYTHON.json calls the Tcl and Tk libraries the system's,
    // although the build has them beside the scripts.
    libraries.extend(
        names()
            .map(|name| tcl.join(format!("{DLL_PREFIX}{name}{DLL_SUFFIX}")))
            .filter(|path| path.is_file()),
    );

    let mut scripts: BTreeSet<_> = metadata["tcl_library_paths"]
        .as_array()
        .context("PYTHON.json names no `tcl_library_paths`")?
        .iter()
        .filter_map(Value::as_str)
        .map(|path| tcl.join(path))
        .collect();
    // On Unix, PYTHON.json leaves out the directories of Tcl itself, such as
    // `tcl9.0` and `tcl9`. Tcl names its library after the first, and the
    // second after its major version.
    for entry in fs::read_dir(&tcl).with_context(|| format!("cannot read {}", tcl.display()))? {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && let Some(directory) = entry.file_name().to_str()
            && names().any(|name| name.starts_with(directory))
        {
            scripts.insert(entry.path());
        }
    }
    Ok(Tk { libraries, scripts })
}

#[cfg(test)]
mod tests;
