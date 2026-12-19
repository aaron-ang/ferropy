//! Unpack the program and its shared standard library once per archive.
//!
//! The binary stores two hexadecimal cache keys, the standard library zip
//! length as 16 hex digits, and the two zips. Each directory appears only
//! once extraction succeeds. A rebuilt program gets its own directory and
//! reuses the same interpreter home.

use std::{
    error::Error,
    fs::{self, File},
    io::Cursor,
    path::{Path, PathBuf},
    str,
};

use tempfile::TempDir;
use zip::ZipArchive;

use crate::cache::{COMPLETE, HASH, MARKER};

const SECTION: &str = "ferropy";
/// The separator of the list that `CPython` reads its home as.
const DELIMITER: char = if cfg!(windows) { ';' } else { ':' };

pub(crate) struct Directories {
    pub(crate) run: PathBuf,
    pub(crate) home: PathBuf,
    // Keep both shared locks until the interpreter exits, including while
    // workers start or import modules after the program has changed directory.
    _locks: [File; 2],
}

fn hex(bytes: &[u8], len: usize) -> Option<(&str, &[u8])> {
    let (digits, rest) = bytes.split_at_checked(len)?;
    digits
        .iter()
        .all(u8::is_ascii_hexdigit)
        .then_some((str::from_utf8(digits).ok()?, rest))
}

/// Resolve both archives, rejecting malformed keys before joining any paths.
pub(crate) fn directories(cache: &Path) -> Result<Directories, String> {
    let section = libsui::find_section(SECTION)
        .ok()
        .flatten()
        .ok_or("the binary holds no program")?;
    let damaged = "the binary's program is damaged";
    let (home_key, rest) = hex(section, HASH).ok_or(damaged)?;
    let (run_key, rest) = hex(rest, HASH).ok_or(damaged)?;
    let (length, archives) = hex(rest, 16).ok_or(damaged)?;
    let size = usize::from_str_radix(length, 16).map_err(|_| damaged)?;
    let (stdlib, program) = archives.split_at_checked(size).ok_or(damaged)?;
    // CPython splits its home at the separator, as `PYTHONHOME` does, and no
    // escape keeps a path that holds one whole.
    if cache.to_string_lossy().contains(DELIMITER) {
        return Err(format!(
            "the cache directory {} holds `{DELIMITER}`, which separates paths in CPython's home; \
             set FERROPY_CACHE_DIR to a directory without it",
            cache.display()
        ));
    }
    let run = cache.join("run");
    let home = cache.join("stdlib");
    let (run, program_lock) = unpack(program, &run, run_key)
        .map_err(|error| format!("cannot unpack the program into {}: {error}", run.display()))?;
    let (home, stdlib_lock) = unpack(stdlib, &home, home_key).map_err(|error| {
        format!(
            "cannot unpack the standard library into {}: {error}",
            home.display()
        )
    })?;
    Ok(Directories {
        run,
        home,
        _locks: [program_lock, stdlib_lock],
    })
}

// Unpack into a temporary directory beside the final one, then rename it
// into place, holding the archive's lock. A directory without the marker,
// such as one a cache cleaner emptied, is replaced.
fn unpack(archive: &[u8], run: &Path, hash: &str) -> Result<(PathBuf, File), Box<dyn Error>> {
    let dir = run.join(hash);
    fs::create_dir_all(run)?;
    // The short exclusive lock covers the handoff to the shared marker
    // lock. Cleanup cannot remove a directory between discovery and use.
    let gate = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.with_extension("lock"))?;
    gate.lock()?;
    let marker = dir.join(COMPLETE);
    if !marker.is_file() {
        extract(archive, run, &dir)?;
    }
    let lease = File::open(marker)?;
    lease.lock_shared()?;
    Ok((dir, lease))
}

fn extract(archive: &[u8], run: &Path, dir: &Path) -> Result<(), Box<dyn Error>> {
    let temporary = TempDir::new_in(run)?;
    ZipArchive::new(Cursor::new(archive))?.extract(temporary.path())?;
    fs::write(temporary.path().join(COMPLETE), MARKER)?;
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::rename(temporary.path(), dir)?;
    let _ = temporary.keep();
    Ok(())
}
