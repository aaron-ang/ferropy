//! Remove only complete cache entries managed by hosts that take shared
//! locks. Leave the lock files in place so a waiting process and a new one
//! always agree on the same lock. Remove the temporary executables that
//! killed runs left too.

use std::{
    fs::{self, File, TryLockError},
    io::{self, Read as _},
    path::Path,
};

use anyhow::{Context, Error, Result};

use ferropy::build;

use crate::cache::{self, COMPLETE, HASH, MARKER};

pub(super) fn run() -> Result<()> {
    let root = cache::root().map_err(Error::msg)?;
    let mut removed = 0;
    for kind in ["run", "stdlib"] {
        let dir = root.join(kind);
        removed += clean(&dir).with_context(|| format!("cannot clean {}", dir.display()))?;
    }
    removed += build::remove_abandoned_executables()?;
    println!(
        "Removed {removed} cache {}",
        if removed == 1 { "entry" } else { "entries" }
    );
    Ok(())
}

fn clean(dir: &Path) -> io::Result<usize> {
    if !file_type(dir)?.is_some_and(|kind| kind.is_dir()) {
        return Ok(0);
    }
    let mut removed = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.len() != HASH
            || !bytes.iter().all(u8::is_ascii_hexdigit)
            || !entry.file_type()?.is_dir()
        {
            continue;
        }
        let path = entry.path();
        let Some(_gate) = exclusive(&path.with_extension("lock"))? else {
            continue;
        };
        let Some(mut lease) = exclusive(&path.join(COMPLETE))? else {
            continue;
        };
        if lease.metadata()?.len() != MARKER.len() as u64 {
            continue;
        }
        let mut marker = [0; MARKER.len()];
        lease.read_exact(&mut marker)?;
        if marker == MARKER {
            drop(lease);
            fs::remove_dir_all(path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

// Never follow a symlink to a directory or lock outside the cache.
fn file_type(path: &Path) -> io::Result<Option<fs::FileType>> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(Some(meta.file_type())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

// A missing lock or marker can also mean another cleaner got there first.
fn exclusive(path: &Path) -> io::Result<Option<File>> {
    if !file_type(path)?.is_some_and(|kind| kind.is_file()) {
        return Ok(None);
    }
    let file = match File::options().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}
