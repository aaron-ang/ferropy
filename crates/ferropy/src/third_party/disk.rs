//! Read an environment's files. A missing path is absent; any other
//! failure is an error.

use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    path::Path,
};

use anyhow::{Context, Result};

pub(super) fn is_dir(path: &Path) -> Result<bool> {
    let metadata = absent(fs::metadata(path), path)?;
    Ok(metadata.is_some_and(|metadata| metadata.is_dir()))
}

pub(super) fn is_file(path: &Path) -> Result<bool> {
    let metadata = absent(fs::metadata(path), path)?;
    Ok(metadata.is_some_and(|metadata| metadata.is_file()))
}

/// The sorted names in the directory `path` that are UTF-8, as module
/// names are.
pub(super) fn names(path: &Path) -> Result<Vec<String>> {
    let Some(entries) = absent(fs::read_dir(path), path)? else {
        return Ok(Vec::new());
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read {}", path.display()))?;
        names.extend(entry.file_name().into_string());
    }
    names.sort();
    Ok(names)
}

pub(super) fn open(path: &Path) -> Result<Option<File>> {
    absent(File::open(path), path)
}

pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    absent(fs::read(path), path)
}

pub(super) fn text(path: &Path) -> Result<Option<String>> {
    Ok(read(path)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

/// Report whether `relative` names a file below `root` through directories
/// alone, with no link that can lead outside it.
pub(super) fn is_plain(root: &Path, relative: &Path) -> Result<bool> {
    let mut path = root.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let Some(metadata) = absent(fs::symlink_metadata(&path), &path)? else {
            return Ok(false);
        };
        let last = parts.peek().is_none();
        if !(if last {
            metadata.is_file()
        } else {
            metadata.is_dir()
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn absent<T>(result: io::Result<T>, path: &Path) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    #[test]
    fn refuses_paths_through_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("real")).unwrap();
        fs::write(root.join("real/file"), "").unwrap();
        symlink(root.join("real"), root.join("link")).unwrap();
        symlink(root.join("real/file"), root.join("real/alias")).unwrap();
        assert!(is_plain(root, Path::new("real/file")).unwrap());
        assert!(!is_plain(root, Path::new("link/file")).unwrap());
        assert!(!is_plain(root, Path::new("real/alias")).unwrap());
    }

    #[test]
    fn treats_only_missing_paths_as_absent() {
        let dir = tempfile::tempdir().unwrap();
        let denied = dir.path().join("denied");
        fs::create_dir(&denied).unwrap();
        assert_eq!(
            names(&dir.path().join("missing")).unwrap(),
            Vec::<String>::new()
        );
        fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads the directory anyway.
        let enforced = fs::read_dir(&denied).is_err();
        let listed = names(&denied);
        fs::set_permissions(&denied, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(listed.is_err(), enforced);
    }
}
