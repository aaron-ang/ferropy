//! Unpack the program's archive into the cache, once per archive.
//!
//! ferropy stores the archive in this binary's `ferropy` section, after the
//! archive's SHA-256 in hexadecimal. The archive unpacks into
//! `<cache>/run/<hash>/`, where `<cache>` is `FERROPY_CACHE_DIR` or
//! ferropy's directory in the user's cache. The directory appears only once
//! it is complete, with a `.complete` marker last, so a binary that finds the
//! marker runs from it. Runs that find no marker take `<hash>.lock` in turn,
//! and the first unpacks. A rebuilt binary, with another hash, leaves running
//! copies of the old one alone.

use std::{
    env,
    error::Error,
    fs::{self, File},
    io::Cursor,
    path::{self, Path, PathBuf},
    str,
};

use etcetera::BaseStrategy as _;
use tempfile::TempDir;
use zip::ZipArchive;

const SECTION: &str = "ferropy";
const HASH: usize = 64;
const COMPLETE: &str = ".complete";
/// The separator of the list that `CPython` reads its home as.
const DELIMITER: char = if cfg!(windows) { ';' } else { ':' };

/// Return the directory that holds the unpacked archive, unpacking it first
/// if no earlier run has.
///
/// # Errors
///
/// Returns a message if the binary holds no archive, the cache's path holds
/// the list separator of `CPython`'s home or the archive cannot be unpacked.
pub(crate) fn dir(cache: &Path) -> Result<PathBuf, String> {
    let section = libsui::find_section(SECTION)
        .ok()
        .flatten()
        .ok_or("the binary holds no program")?;
    let (hash, archive) = section
        .split_at_checked(HASH)
        .filter(|(hash, _)| hash.iter().all(u8::is_ascii_hexdigit))
        .ok_or("the binary's program is damaged")?;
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
    let hash = str::from_utf8(hash).unwrap_or_default();
    let dir = run.join(hash);
    if dir.join(COMPLETE).is_file() {
        return Ok(dir);
    }
    unpack(archive, &run, hash)
        .map_err(|error| format!("cannot unpack the program into {}: {error}", run.display()))?;
    Ok(dir)
}

/// Resolve the cache directory before the program starts.
///
/// # Errors
///
/// Returns a message if the configured path or user cache cannot be resolved.
pub(crate) fn cache() -> Result<PathBuf, String> {
    if let Some(dir) = env::var_os("FERROPY_CACHE_DIR").filter(|dir| !dir.is_empty()) {
        return path::absolute(dir)
            .map_err(|error| format!("cannot resolve FERROPY_CACHE_DIR: {error}"));
    }
    let strategy = etcetera::choose_base_strategy()
        .map_err(|error| format!("cannot find the cache directory: {error}"))?;
    Ok(strategy.cache_dir().join("ferropy"))
}

// Unpack into a temporary directory beside the final one, then rename it
// into place, holding the archive's lock. A directory without the marker,
// such as one a cache cleaner emptied, is replaced.
fn unpack(archive: &[u8], run: &Path, hash: &str) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(run)?;
    let _lock = File::create(run.join(format!("{hash}.lock")))
        .and_then(|file| file.lock().map(|()| file))?;
    let dir = run.join(hash);
    if dir.join(COMPLETE).is_file() {
        return Ok(());
    }
    let temporary = TempDir::new_in(run)?;
    ZipArchive::new(Cursor::new(archive))?.extract(temporary.path())?;
    fs::write(temporary.path().join(COMPLETE), "")?;
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::rename(temporary.path(), &dir)?;
    let _ = temporary.keep();
    Ok(())
}
