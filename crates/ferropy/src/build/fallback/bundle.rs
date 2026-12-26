//! Write the zip archives that the host unpacks and runs: the program's
//! modules and the installed distributions it imports in `program/`, the
//! standard library where a `CPython` installation keeps it and the licenses
//! of the code in the binary. The entry directory comes first on `sys.path`, so no
//! module of the program shares a directory with the standard library.

use std::{
    collections::BTreeSet,
    fs,
    io::{Cursor, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{distribution::Python, libraries};
use crate::build::resources::{self, LICENSES, Resources, layout};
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

const SKIPPED: &[&str] = &["lib-dynload", "site-packages"];

/// Archive the program and the distributions it imports.
pub(super) fn archive(sources: &Sources, resources: &Resources) -> Result<Vec<u8>> {
    let mut zip = Archive::new();
    let prefix = resources.prefix();
    if resources.depth > 0 {
        zip.file(layout::LOCATION, prefix.trim_end_matches('/').as_bytes())?;
    }
    // The entry file runs as `__main__.py` and is also importable by its
    // name. Other modules keep their paths, so imports resolve as from the
    // directory.
    let mut directories = BTreeSet::from([prefix.clone()]);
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
            directories.insert(format!("{prefix}{}/", parts[..depth].join("/")));
        }
        if index == 0 {
            zip.file(&format!("{prefix}__main__.py"), &contents)?;
            if relative == "__main__.py" {
                continue;
            }
        }
        zip.file(&format!("{prefix}{relative}"), &contents)?;
    }
    for &(name, contents) in &sources.embedded {
        if let Some((parent, _)) = name.rsplit_once('/') {
            directories.insert(format!("{prefix}{parent}/"));
        }
        zip.file(&format!("{prefix}{name}"), contents.as_bytes())?;
    }
    directories.extend(resources.directories.iter().cloned());
    for directory in &directories {
        zip.directory(directory)?;
    }
    for (path, name) in &sources.files {
        if !name.starts_with(LICENSES)
            && sources
                .embedded
                .iter()
                .any(|(embedded, _)| embedded == name)
        {
            continue;
        }
        let name = resources::archive_name(&prefix, name);
        if name.ends_with('/') {
            if !directories.contains(&name) {
                zip.directory(&name)?;
            }
        } else {
            let contents =
                fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
            zip.file(&name, &contents)?;
        }
    }
    for (name, contents) in &resources.files {
        zip.file(name, contents)?;
    }
    zip.finish()
}

/// Return the shared archive of the standard library, extension modules
/// and licenses of the `CPython` build
/// `python`, described by its `metadata`.
///
/// Only the build and this code decide its contents, so it is written once
/// beside the build.
///
/// # Errors
///
/// Returns an error if the build cannot be read.
pub(super) fn stdlib(python: &Python, metadata: &Value) -> Result<Vec<u8>> {
    python.cached(
        "stdlib",
        "zip",
        concat!(
            include_str!("bundle.rs"),
            "\0",
            include_str!("libraries.rs")
        ),
        |bytes| {
            ZipArchive::new(Cursor::new(&bytes)).ok()?;
            Some(bytes)
        },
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
    let prefix = stdlib
        .strip_prefix(&install)
        .context("the standard library lies outside the installation")?
        .to_string_lossy()
        .replace('\\', "/");

    let mut zip = Archive::new();
    zip.stdlib(&stdlib, &format!("{prefix}/"), true)?;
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

    // Packages keep their resources; top-level files remain Python modules.
    // Bytecode depends on runtime activity; build inputs are not runtime resources.
    fn stdlib(&mut self, dir: &Path, prefix: &str, top: bool) -> Result<()> {
        let left_out = |name: &str| top && MISSING.contains(&name);
        for path in sorted(dir)? {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let kind = fs::symlink_metadata(&path)?.file_type();
            if kind.is_dir() {
                if !(name == "__pycache__"
                    || left_out(&name)
                    || top && (SKIPPED.contains(&name.as_ref()) || name.starts_with("config-")))
                {
                    self.stdlib(&path, &format!("{prefix}{name}/"), false)?;
                }
            } else if kind.is_file()
                && (!top || name.ends_with(".py"))
                && !name.strip_suffix(".py").is_some_and(left_out)
                && !matches!(
                    path.extension().and_then(|suffix| suffix.to_str()),
                    Some("pyc" | "pyo" | "o" | "obj" | "a" | "lib")
                )
            {
                self.file(&format!("{prefix}{name}"), &fs::read(&path)?)?;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<u8>> {
        let bytes = self.0.finish()?.into_inner();
        let mut archive = ZipArchive::new(Cursor::new(&bytes))?;
        for index in 0..archive.len() {
            let file = archive.by_index_raw(index)?;
            let name = file.name()?;
            let enclosed = file.enclosed_name().with_context(|| {
                format!("archive path `{name}` cannot be extracted on this platform")
            })?;
            if enclosed != Path::new(name.as_ref()) {
                bail!("archive path `{name}` is not a normalized relative path");
            }
        }
        Ok(bytes)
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
