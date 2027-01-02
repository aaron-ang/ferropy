//! Write the zip archives that the host unpacks and runs: the program's
//! modules in `program/`, the installed distributions it imports in `site/`,
//! with a directory for each entry of `sys.path` they come from, the standard
//! library where a `CPython` installation keeps it and the licenses of the
//! code in the binary. The entry directory comes first on `sys.path`, so no
//! module of the program shares a directory with the standard library.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{distribution::Python, libraries, tk};
use crate::build::resources::{self, LICENSES, Resources, layout};
use crate::codegen::Sources;
use crate::third_party::{self, Location};

/// Standard library packages the archive leaves out: `CPython`'s test suite
/// would double every binary.
pub(in crate::build) const MISSING: &[&str] = &["test"];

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
    for file in &sources.files {
        if file.location == Location::Program
            && sources
                .embedded
                .iter()
                .any(|(embedded, _)| *embedded == file.name)
        {
            continue;
        }
        let path = &file.path;
        let name = resources::archive_name(&prefix, file.location, &file.name);
        if name.ends_with('/') {
            if !directories.contains(&name) {
                zip.directory(&name)?;
            }
        } else {
            let contents =
                fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
            zip.file(&name, &third_party::without_local_paths(&name, contents)?)?;
        }
    }
    for (name, contents) in &resources.files {
        zip.file(name, contents)?;
    }
    zip.finish()
}

/// Return the shared archive of the standard library, extension modules
/// and licenses of the `CPython` build
/// `python`, described by its `metadata`, for the program `sources`
/// describes.
///
/// Only the build, this code and whether the program imports Tk decide its
/// contents, so it is written once beside the build with Tk and once
/// without.
///
/// # Errors
///
/// Returns an error if the build cannot be read.
pub(super) fn stdlib(python: &Python, metadata: &Value, sources: &Sources) -> Result<Vec<u8>> {
    let tk = tk::PACKAGES
        .iter()
        .any(|package| sources.standard_library.contains(*package));
    python.cached(
        if tk { "stdlib-tk" } else { "stdlib" },
        "zip",
        concat!(
            include_str!("bundle.rs"),
            "\0",
            include_str!("libraries.rs"),
            "\0",
            include_str!("tk.rs")
        ),
        |bytes| {
            ZipArchive::new(Cursor::new(&bytes)).ok()?;
            Some(bytes)
        },
        || write_stdlib(&python.dir, metadata, tk),
    )
}

fn write_stdlib(python: &Path, metadata: &Value, tk: bool) -> Result<Vec<u8>> {
    let path = |key: &str| {
        metadata["python_paths"][key]
            .as_str()
            .map(|path| python.join(path))
            .with_context(|| format!("PYTHON.json names no `{key}` directory"))
    };
    let (install, stdlib) = (path("data")?, path("stdlib")?);
    let installed = |path: &Path| {
        let name = path
            .strip_prefix(&install)
            .with_context(|| format!("{} lies outside the installation", path.display()))?;
        Ok::<_, anyhow::Error>(name.to_string_lossy().replace('\\', "/"))
    };
    let prefix = installed(&stdlib)?;
    let left_out = if tk {
        MISSING.to_vec()
    } else {
        [MISSING, tk::PACKAGES].concat()
    };

    let mut zip = Archive::new();
    zip.stdlib(&stdlib, &format!("{prefix}/"), Some(&left_out))?;
    // CPython warns unless it finds the directory of extension modules
    // that load from files: `DLLs` on Windows, which holds them, and
    // `lib-dynload` in the standard library elsewhere, which a static build
    // leaves empty.
    let mut extensions: BTreeMap<_, _> = libraries::extensions(python, metadata)?
        .into_iter()
        .map(|(path, name)| (name, path))
        .collect();
    if extensions.is_empty() {
        zip.directory(&format!("{prefix}/lib-dynload/"))?;
    }
    if tk {
        let tk = tk::find(python, metadata)?;
        for path in tk.libraries {
            extensions.insert(installed(&path)?, path);
        }
        for dir in tk.scripts {
            zip.stdlib(&dir, &format!("{}/", installed(&dir)?), None)?;
        }
    }
    for (name, path) in extensions {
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
    // Only the standard library's own directory has packages to leave out.
    fn stdlib(&mut self, dir: &Path, prefix: &str, missing: Option<&[&str]>) -> Result<()> {
        let top = missing.is_some();
        let left_out = |name: &str| missing.is_some_and(|missing| missing.contains(&name));
        for path in sorted(dir)? {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let kind = fs::symlink_metadata(&path)?.file_type();
            if kind.is_dir() {
                if !(name == "__pycache__"
                    || left_out(&name)
                    || top && (SKIPPED.contains(&name.as_ref()) || name.starts_with("config-")))
                {
                    self.stdlib(&path, &format!("{prefix}{name}/"), None)?;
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
