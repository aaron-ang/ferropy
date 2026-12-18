//! Write the zip archive that the host unpacks and runs: the program's
//! modules and the installed distributions it imports in `program/`, the
//! standard library where a `CPython` installation keeps it and the licenses
//! of the code in the binary. `program/` comes first on `sys.path`, so no
//! module of the program shares a directory with the standard library.

use std::{
    collections::BTreeSet,
    fs,
    io::{Cursor, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde_json::Value;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{distribution::Python, libraries};
use crate::codegen::Sources;

/// Standard library packages the archive leaves out: Tk needs its Tcl
/// scripts on disk, and `CPython`'s test suite would double every binary.
pub(in crate::build) const MISSING: &[&str] = &[
    "_tkinter",
    "idlelib",
    "test",
    "tkinter",
    "turtle",
    "turtledemo",
];

// The directory of the program's modules and installed distributions.
const PROGRAM: &str = "program/";

// The directory of the licenses of the code in the binary.
const LICENSES: &str = "ferropy-licenses/";

// Directories that hold no importable standard library code.
const SKIPPED: &[&str] = &["lib-dynload", "site-packages"];

/// Return the archive for `sources`: the program's entries, then those of
/// `stdlib`, which [`stdlib`] returns, copied without compressing them again.
pub(super) fn archive(sources: &Sources, stdlib: ZipArchive<Cursor<Vec<u8>>>) -> Result<Vec<u8>> {
    let mut zip = Archive::new();
    // The entry file runs as `__main__.py` and is also importable by its
    // name. Other modules keep their paths, so imports resolve as from the
    // directory.
    let mut directories = BTreeSet::from([PROGRAM.to_owned()]);
    for (index, module) in sources.modules.iter().enumerate() {
        let contents = fs::read(module).with_context(|| format!("cannot read {module}"))?;
        let relative = module
            .strip_prefix(&sources.root)
            .context("a module lies outside the program's directory")?
            .as_str()
            .replace('\\', "/");
        let mut parts: Vec<&str> = relative.split('/').collect();
        parts.pop();
        for depth in 1..=parts.len() {
            directories.insert(format!("{PROGRAM}{}/", parts[..depth].join("/")));
        }
        if index == 0 {
            zip.file(&format!("{PROGRAM}__main__.py"), &contents)?;
            if relative == "__main__.py" {
                continue;
            }
        }
        zip.file(&format!("{PROGRAM}{relative}"), &contents)?;
    }
    for directory in &directories {
        zip.directory(directory)?;
    }
    for (path, name) in &sources.files {
        let name = if name.starts_with(LICENSES) {
            name.clone()
        } else {
            format!("{PROGRAM}{name}")
        };
        if name.ends_with('/') {
            zip.directory(&name)?;
        } else {
            let contents =
                fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
            zip.file(&name, &contents)?;
        }
    }
    zip.0.merge_archive(stdlib)?;
    zip.finish()
}

/// Return the archive of what every program's archive ends with: the
/// standard library, extension modules and licenses of the `CPython` build
/// `python`, described by its `metadata`.
///
/// Only the build and this code decide its contents, so it is written once
/// beside the build.
///
/// # Errors
///
/// Returns an error if the build cannot be read.
pub(super) fn stdlib(python: &Python, metadata: &Value) -> Result<ZipArchive<Cursor<Vec<u8>>>> {
    python.cached(
        "stdlib",
        "zip",
        concat!(
            include_str!("bundle.rs"),
            "\0",
            include_str!("libraries.rs")
        ),
        |bytes| ZipArchive::new(Cursor::new(bytes)).ok(),
        || write_stdlib(&python.dir, metadata),
    )
}

fn write_stdlib(python: &Path, metadata: &Value) -> Result<Vec<u8>> {
    let path = |key: &str| {
        metadata["python_paths"][key]
            .as_str()
            .map(|path| python.join(path))
            .with_context(|| format!("PYTHON.json names no `{key}` directory"))
    };
    let (install, stdlib) = (path("data")?, path("stdlib")?);
    let tag = metadata["python_implementation_cache_tag"]
        .as_str()
        .context("PYTHON.json names no cache tag")?;
    let prefix = stdlib
        .strip_prefix(&install)
        .context("the standard library lies outside the installation")?
        .to_string_lossy()
        .replace('\\', "/");

    let mut zip = Archive::new();
    zip.stdlib(&stdlib, &format!("{prefix}/"), true, tag)?;
    // CPython warns unless it finds the directory of extension modules
    // that load from files: `DLLs` on Windows, which holds them, and
    // `lib-dynload` in the standard library elsewhere, which a static build
    // leaves empty.
    let extensions = libraries::extensions(python, metadata)?;
    if extensions.is_empty() {
        zip.directory(&format!("{prefix}/lib-dynload/"))?;
    }
    for (path, name) in extensions {
        zip.file(
            &name,
            &fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?,
        )?;
    }
    let licenses = python.join("licenses");
    for entry in sorted(&licenses)? {
        let name = entry.file_name().unwrap_or_default().to_string_lossy();
        zip.file(&format!("{LICENSES}{name}"), &fs::read(&entry)?)?;
    }
    zip.finish()
}

struct Archive(ZipWriter<Cursor<Vec<u8>>>);

impl Archive {
    fn new() -> Self {
        Self(ZipWriter::new(Cursor::new(Vec::new())))
    }

    fn file(&mut self, name: &str, contents: &[u8]) -> Result<()> {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        self.0.start_file(name, options)?;
        self.0.write_all(contents)?;
        Ok(())
    }

    fn directory(&mut self, name: &str) -> Result<()> {
        self.0.add_directory(name, SimpleFileOptions::default())?;
        Ok(())
    }

    // Add each module's source, for tracebacks, and its compiled form from
    // the build's `__pycache__`. `top` is the standard library's own
    // directory.
    fn stdlib(&mut self, dir: &Path, prefix: &str, top: bool, tag: &str) -> Result<()> {
        let suffix = format!(".{tag}.pyc");
        let left_out = |name: &str| top && MISSING.contains(&name);
        for path in sorted(dir)? {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() {
                if name == "__pycache__" {
                    for compiled in sorted(&path)? {
                        let file = compiled.file_name().unwrap_or_default().to_string_lossy();
                        if let Some(module) = file.strip_suffix(&suffix)
                            && !left_out(module)
                        {
                            let mut bytes = fs::read(&compiled)?;
                            unchecked(&mut bytes);
                            self.file(&format!("{prefix}__pycache__/{file}"), &bytes)?;
                        }
                    }
                } else if !(left_out(&name)
                    || top && (SKIPPED.contains(&name.as_ref()) || name.starts_with("config-")))
                {
                    self.stdlib(&path, &format!("{prefix}{name}/"), false, tag)?;
                }
            } else if let Some(module) = name.strip_suffix(".py")
                && !left_out(module)
            {
                self.file(&format!("{prefix}{name}"), &fs::read(&path)?)?;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<u8>> {
        Ok(self.0.finish()?.into_inner())
    }
}

// Mark a compiled module as hash-based and unchecked (PEP 552), so CPython
// uses it without comparing it with the source's timestamp, which
// unpacking does not keep.
fn unchecked(pyc: &mut [u8]) {
    if let Some(flags) = pyc.get_mut(4..8) {
        flags.copy_from_slice(&1_u32.to_le_bytes());
    }
}

fn sorted(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut entries = fs::read_dir(dir)
        .with_context(|| format!("cannot read {}", dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    Ok(entries)
}

#[cfg(test)]
mod tests;
