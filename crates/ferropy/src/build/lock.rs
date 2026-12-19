//! Lock a program's build directory so that builds of one program run one at
//! a time.
//!
//! Cargo locks its target directory, but the generated sources and the
//! fallback binary live in the build directory. A build holds this lock from
//! its first write there until the result and its libraries have been copied
//! to their destination.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

/// Lock the build directory `dir` of the program `name`, creating it if
/// needed. The lock lasts until the returned file is dropped.
pub(super) fn acquire(dir: &Path, name: &str) -> Result<File> {
    let file = open(dir, name)?;
    // Without a notice, a build waiting here would look hung.
    let locked = match file.try_lock() {
        Err(TryLockError::WouldBlock) => {
            eprintln!("waiting for another build of {name}");
            file.lock()
        }
        result => result.map_err(io::Error::from),
    };
    locked.with_context(|| {
        format!(
            "cannot lock the build directory {}; the file system may not support locks",
            dir.display()
        )
    })?;
    Ok(file)
}

fn open(dir: &Path, name: &str) -> Result<File> {
    fs::create_dir_all(dir)
        .with_context(|| format!("cannot create the build directory {}", dir.display()))?;
    let path = path(dir, name);
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))
}

// A fallback executable beside the lock can have any program name, so the
// lock file takes a name that the executable cannot.
fn path(dir: &Path, name: &str) -> PathBuf {
    let lock = if name.starts_with('.') {
        "ferropy.lock"
    } else {
        ".ferropy.lock"
    };
    dir.join(lock)
}

#[cfg(test)]
mod tests;
