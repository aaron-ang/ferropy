//! Find the zip archives that `.pth` files add to `sys.path`.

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
    /// Report whether zipimport imports the top-level module `top` from
    /// this archive.
    pub(super) fn holds(&self, top: &str) -> bool {
        ["py", "pyc", "/__init__.py", "/__init__.pyc"]
            .iter()
            .map(|suffix| {
                let dot = if suffix.starts_with('/') { "" } else { "." };
                format!("{top}{dot}{suffix}")
            })
            .any(|name| self.names.contains(&name))
    }
}

/// The archives the `.pth` files in `directory` name, which zipimport
/// recognizes by their content whatever their names.
///
/// # Errors
///
/// Returns an error if a file exists but cannot be read.
pub(super) fn listed(directory: &Path) -> Result<Vec<Archive>> {
    let mut found = Vec::new();
    for name in disk::names(directory)? {
        // `site` matches the suffix case-sensitively.
        if Path::new(&name).extension() != Some(OsStr::new("pth")) || name.starts_with('.') {
            continue;
        }
        let text = disk::text(&directory.join(name))?.unwrap_or_default();
        for line in text.lines().map(str::trim_end) {
            if line.is_empty()
                || line.starts_with('#')
                || line.starts_with("import ")
                || line.starts_with("import\t")
            {
                continue;
            }
            let path = directory.join(line);
            if disk::is_dir(&path)? {
                continue;
            }
            let Some(file) = disk::open(&path)? else {
                continue;
            };
            if let Ok(archive) = ZipArchive::new(file) {
                let names = archive.file_names().flatten().map(String::from).collect();
                found.push(Archive { path, names });
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_only_what_zipimport_imports() {
        let names = [
            "foo.txt",
            "foo/data.txt",
            "bar.py",
            "pkg/__init__.pyc",
            "ns/x.py",
        ];
        let archive = Archive {
            path: PathBuf::new(),
            names: names.map(str::to_owned).to_vec(),
        };
        assert!(!archive.holds("foo"));
        assert!(archive.holds("bar"));
        assert!(archive.holds("pkg"));
        assert!(!archive.holds("ns"));
    }
}
