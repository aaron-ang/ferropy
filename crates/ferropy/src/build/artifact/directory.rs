//! Private directories for temporary executables, in a parent that holds
//! nothing else.
//!
//! Each directory `<name>/` has a lock file `<name>.lock` beside it, which
//! its owner keeps locked while the directory is in use. An owner that is
//! killed before it removes its directory leaves the lock free, so creating
//! a directory first removes each sibling whose lock it can take. The lock
//! file exists and is locked before its directory is created, and is
//! removed only after the directory is gone, so no directory is left
//! without one.

use std::{
    ffi::OsStr,
    fs::{self, DirEntry, File, TryLockError},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use backon::{BlockingRetryable as _, ExponentialBuilder};
#[cfg(unix)]
use rustix::io::{self as unix, FdFlags};

const LOCK: &str = "lock";

/// A directory that exists until this value is dropped.
#[derive(Debug)]
pub(super) struct Directory {
    path: PathBuf,
    executable: PathBuf,
    lock: PathBuf,
    #[cfg_attr(windows, allow(dead_code, reason = "keeps the lock while it is open"))]
    file: File,
}

impl Directory {
    /// Create a directory in `parent` for the executable named `executable`,
    /// after removing the directories in `parent` that no process owns.
    pub(super) fn create(parent: &Path, executable: &OsStr) -> Result<Self> {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
        sweep(parent);
        loop {
            let (mut file, lock) = tempfile::Builder::new()
                .prefix("")
                .suffix(&format!(".{LOCK}"))
                .tempfile_in(parent)
                .and_then(|file| file.keep().map_err(|error| error.error))
                .with_context(|| format!("cannot create a lock file in {}", parent.display()))?;
            match file.try_lock() {
                Ok(()) => {}
                // A sweep took the new lock first and is removing the file.
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(error)) => {
                    let _ = fs::remove_file(&lock);
                    return Err(error).with_context(|| {
                        format!(
                            "cannot lock {}; the file system may not support locks",
                            lock.display()
                        )
                    });
                }
            }
            // A sweep took and released the lock before this process took it.
            if !lock.is_file() {
                continue;
            }
            // A sweep reads the name to remove the executable first. Unix
            // names need not be Unicode, but there the program holds the lock.
            let written = executable
                .to_str()
                .map_or(Ok(()), |name| file.write_all(name.as_bytes()));
            let path = lock.with_extension("");
            let created = written.and_then(|()| fs::create_dir(&path));
            match created {
                Ok(()) => {
                    return Ok(Self {
                        executable: path.join(executable),
                        path,
                        lock,
                        file,
                    });
                }
                // Not this process's directory, so leave it alone.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let _ = fs::remove_file(&lock);
                }
                Err(error) => {
                    let _ = fs::remove_file(&lock);
                    return Err(error).with_context(|| format!("cannot create {}", path.display()));
                }
            }
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Let the processes this one starts inherit the lock, so the directory
    /// stays while they run even if this process is killed first. Windows
    /// releases a lock when the process that took it exits, whoever else
    /// holds the file open, so there it ends with this process.
    pub(super) fn share_lock(&self) -> io::Result<()> {
        #[cfg(unix)]
        unix::fcntl_setfd(&self.file, FdFlags::empty())?;
        Ok(())
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        // Windows can refuse to remove an executable for a moment after its
        // process exits.
        let removed = (|| remove(&self.path, Some(&self.executable)))
            .retry(ExponentialBuilder::default())
            .when(|error| cfg!(windows) && error.kind() != io::ErrorKind::NotFound)
            .call();
        release(removed, &self.lock);
    }
}

/// Remove each directory in `parent` whose lock no process holds, and return
/// how many were removed. Directories that cannot be removed yet, such as
/// those of programs still running on Windows, are left for a later sweep.
pub(super) fn sweep(parent: &Path) -> usize {
    let Ok(entries) = fs::read_dir(parent) else {
        return 0;
    };
    entries.flatten().filter(reclaim).count()
}

fn reclaim(entry: &DirEntry) -> bool {
    let lock = entry.path();
    if lock.extension() != Some(OsStr::new(LOCK))
        || !entry.file_type().is_ok_and(|kind| kind.is_file())
    {
        return false;
    }
    let Ok(mut file) = File::options().read(true).write(true).open(&lock) else {
        return false;
    };
    if file.try_lock().is_err() {
        return false;
    }
    let dir = lock.with_extension("");
    // Never reach through a link to remove files outside the parent.
    match fs::symlink_metadata(&dir) {
        Ok(meta) if !meta.is_dir() => return false,
        Err(error) if error.kind() != io::ErrorKind::NotFound => return false,
        _ => {}
    }
    let mut name = String::new();
    let named = file.read_to_string(&mut name).is_ok()
        && Path::new(&name).file_name() == Some(OsStr::new(&name));
    let executable = named.then(|| dir.join(&name));
    release(remove(&dir, executable.as_deref()), &lock)
}

// Remove the executable of `dir` first, which fails while it runs on Windows,
// so that a process that still runs it keeps its libraries.
fn remove(dir: &Path, executable: Option<&Path>) -> io::Result<()> {
    if let Some(executable) = executable
        && let Err(error) = fs::remove_file(executable)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error);
    }
    fs::remove_dir_all(dir)
}

// Remove the lock file of a directory if it is gone, given the result of
// removing it, and report whether it existed. The lock file goes last, so a
// directory never outlives it.
fn release(removed: io::Result<()>, lock: &Path) -> bool {
    let existed = removed.is_ok();
    if absent(removed) {
        // A lock file left behind is removed by the next sweep.
        let _ = fs::remove_file(lock);
    }
    existed
}

fn absent(result: io::Result<()>) -> bool {
    result.map_or_else(|error| error.kind() == io::ErrorKind::NotFound, |()| true)
}

#[cfg(test)]
mod tests;
