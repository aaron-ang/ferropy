use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use anyhow::Result;
use zip::ZipArchive;

use super::disk;

/// A zip archive on `sys.path`, with the names of its files.
pub(super) struct Archive {
    pub(super) path: PathBuf,
    names: Vec<String>,
}

impl Archive {
    /// Report whether zipimport imports the module at `path` in this
    /// archive, such as `package/module`.
    pub(super) fn holds(&self, path: &str) -> bool {
        ["py", "pyc", "/__init__.py", "/__init__.pyc"]
            .iter()
            .map(|suffix| {
                let dot = if suffix.starts_with('/') { "" } else { "." };
                format!("{path}{dot}{suffix}")
            })
            .any(|name| self.names.contains(&name))
    }

    /// Report whether zipimport of Python 3.`minor` finds a directory at
    /// `path`, a portion of a namespace package. Before 3.14, only an entry
    /// of the directory's own makes one.
    pub(super) fn is_dir(&self, path: &str, minor: u8) -> bool {
        let prefix = format!("{path}/");
        self.names
            .iter()
            .any(|name| *name == prefix || minor >= 14 && name.starts_with(&prefix))
    }
}

/// What a `.pth` file adds to `sys.path`.
pub(super) enum Entry {
    Directory(PathBuf),
    Archive(Archive),
}

/// What `site` adds to `sys.path` for the directory `site`, in order: the
/// directory, then the directories and archives its `.pth` files name.
/// zipimport recognizes an archive by its content, whatever its name.
///
/// # Errors
///
/// Returns an error if a file exists but cannot be read.
pub(super) fn entries(site: &Path) -> Result<Vec<Entry>> {
    let mut found = vec![Entry::Directory(site.to_path_buf())];
    for name in disk::names(site)? {
        // `site` matches the suffix case-sensitively.
        if Path::new(&name).extension() != Some(OsStr::new("pth")) || name.starts_with('.') {
            continue;
        }
        let text = disk::text(&site.join(name))?.unwrap_or_default();
        for line in text.lines().map(str::trim_end) {
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with("import ")
                || line.starts_with("import\t")
            {
                continue;
            }
            let path = site.join(line);
            if disk::is_dir(&path)? {
                found.push(Entry::Directory(path));
                continue;
            }
            let Some(file) = disk::open(&path)? else {
                continue;
            };
            if let Ok(archive) = ZipArchive::new(file) {
                let names = archive.file_names().flatten().map(String::from).collect();
                found.push(Entry::Archive(Archive { path, names }));
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
