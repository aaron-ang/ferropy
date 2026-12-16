//! Write the zip archive the host appends to itself: the program's modules,
//! the installed distributions it imports, the standard library and the
//! licenses of the code in the binary.

use std::{
    collections::BTreeSet,
    fs,
    io::{Cursor, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde_json::Value;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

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

// Directories that hold no importable standard library code.
const SKIPPED: &[&str] = &["lib-dynload", "site-packages"];

/// Return the archive for `sources`, with the standard library of the
/// `CPython` build in `python`.
pub(super) fn archive(sources: &Sources, python: &Path) -> Result<Vec<u8>> {
    let metadata: Value = serde_json::from_str(
        &fs::read_to_string(python.join("PYTHON.json")).context("cannot read PYTHON.json")?,
    )
    .context("cannot read PYTHON.json")?;
    let stdlib = python.join(
        metadata["python_paths"]["stdlib"]
            .as_str()
            .context("PYTHON.json names no standard library")?,
    );
    let tag = metadata["python_implementation_cache_tag"]
        .as_str()
        .context("PYTHON.json names no cache tag")?;

    let mut zip = Archive::new();
    // The entry file runs as `__main__.py`, as in a zip application, and is
    // also importable by its name. Other modules keep their paths, so
    // imports resolve as from the directory, and shadow the standard library
    // as they do there.
    let mut shadowed = BTreeSet::new();
    let mut directories = BTreeSet::new();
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
            directories.insert(format!("{}/", parts[..depth].join("/")));
        }
        let top = relative.split('/').next().unwrap_or_default();
        shadowed.insert(top.trim_end_matches(".py").to_owned());
        if index == 0 {
            zip.file("__main__.py", &contents)?;
            let stem = top.trim_end_matches(".py");
            if stem == "__main__" || !is_identifier(stem) {
                continue;
            }
        }
        zip.file(&relative, &contents)?;
    }
    for directory in &directories {
        zip.directory(directory)?;
    }
    for (path, name) in &sources.files {
        if name.ends_with('/') {
            zip.directory(name)?;
        } else {
            let contents =
                fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
            zip.file(name, &contents)?;
        }
    }
    zip.stdlib(&stdlib, "", tag, &shadowed)?;
    let licenses = python.join("licenses");
    for entry in sorted(&licenses)? {
        let name = entry.file_name().unwrap_or_default().to_string_lossy();
        // A directory name that is not an identifier cannot be imported.
        zip.file(&format!("ferropy-licenses/{name}"), &fs::read(&entry)?)?;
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
    // the build's `__pycache__`. zipimport reads `name.pyc` beside
    // `name.py`, not from `__pycache__`. Top-level names in `shadowed`
    // belong to the program.
    fn stdlib(
        &mut self,
        dir: &Path,
        prefix: &str,
        tag: &str,
        shadowed: &BTreeSet<String>,
    ) -> Result<()> {
        let suffix = format!(".{tag}.pyc");
        let top = prefix.is_empty();
        let left_out = |name: &str| top && (MISSING.contains(&name) || shadowed.contains(name));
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
                            self.file(&format!("{prefix}{module}.pyc"), &bytes)?;
                        }
                    }
                } else if !(left_out(&name)
                    || top && (SKIPPED.contains(&name.as_ref()) || name.starts_with("config-")))
                {
                    self.stdlib(&path, &format!("{prefix}{name}/"), tag, shadowed)?;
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

// Mark a compiled module as hash-based and unchecked (PEP 552), so zipimport
// uses it without comparing it with the source's timestamp, which the archive
// does not keep.
fn unchecked(pyc: &mut [u8]) {
    if let Some(flags) = pyc.get_mut(4..8) {
        flags.copy_from_slice(&1_u32.to_le_bytes());
    }
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || first.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

fn sorted(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut entries = fs::read_dir(dir)
        .with_context(|| format!("cannot read {}", dir.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    Ok(entries)
}
