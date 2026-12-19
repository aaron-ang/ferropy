//! Unpack the program and its shared standard library once per archive.
//!
//! The binary stores two hexadecimal cache keys, the standard library zip
//! length as 16 hex digits, and the two zips. Each directory appears only
//! once extraction succeeds. A rebuilt program gets its own directory and
//! reuses the same interpreter home.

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

pub(crate) struct Directories {
    pub(crate) run: PathBuf,
    pub(crate) home: PathBuf,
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
    Ok(Directories {
        run: unpack(program, &run, run_key).map_err(|error| {
            format!("cannot unpack the program into {}: {error}", run.display())
        })?,
        home: unpack(stdlib, &home, home_key).map_err(|error| {
            format!(
                "cannot unpack the standard library into {}: {error}",
                home.display()
            )
        })?,
    })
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
fn unpack(archive: &[u8], run: &Path, hash: &str) -> Result<PathBuf, Box<dyn Error>> {
    let dir = run.join(hash);
    if dir.join(COMPLETE).is_file() {
        return Ok(dir);
    }
    fs::create_dir_all(run)?;
    let _lock = File::create(run.join(format!("{hash}.lock")))
        .and_then(|file| file.lock().map(|()| file))?;
    if dir.join(COMPLETE).is_file() {
        return Ok(dir);
    }
    let temporary = TempDir::new_in(run)?;
    ZipArchive::new(Cursor::new(archive))?.extract(temporary.path())?;
    fs::write(temporary.path().join(COMPLETE), "")?;
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::rename(temporary.path(), &dir)?;
    let _ = temporary.keep();
    Ok(dir)
}
