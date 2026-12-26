//! Unpack the program and its shared standard library once per archive.
//!
//! The binary stores two hexadecimal cache keys, the standard library zip
//! length as 16 hex digits, and the two zips. Each directory appears only
//! once extraction succeeds. A rebuilt program gets its own directory and
//! reuses the same interpreter home.

use std::{
    error::Error,
    fs::{self, File},
    io::{Cursor, Write as _},
    path::{Path, PathBuf},
    str,
};

use fs_mistrust::Mistrust;
use zip::ZipArchive;

use crate::cache::{COMPLETE, HASH, MARKER};

mod staging;

const SECTION: &str = "ferropy";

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
    // Windows and macOS can discover a neighboring ._pth through the actual
    // executable or shared library, so its home must still be set.
    #[cfg(any(windows, target_os = "macos"))]
    {
        let delimiter = if cfg!(windows) { ';' } else { ':' };
        if cache.to_string_lossy().contains(delimiter) {
            return Err(format!(
                "the cache directory {} holds `{delimiter}`, which separates paths in CPython's home; \
                 set FERROPY_CACHE_DIR to a directory without it",
                cache.display()
            ));
        }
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
    #[cfg(unix)]
    let policy = Mistrust::builder()
        .ignore_environment()
        .trust_no_group_id()
        .build()?;
    #[cfg(not(unix))]
    let policy = Mistrust::builder().ignore_environment().build()?;
    let checked = policy
        .verifier()
        .permit_readable()
        .make_secure_dir(run)
        .map_err(|error| {
            format!(
                "unsafe cache directory {}: {error}; set FERROPY_CACHE_DIR to a private directory",
                run.display()
            )
        })?;
    // The short exclusive lock covers the handoff to the shared marker
    // lock. Cleanup cannot remove a directory between discovery and use.
    let gate = checked.open(
        format!("{hash}.lock"),
        File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true),
    )?;
    gate.lock()?;
    let marker = dir.join(COMPLETE);
    if !marker.is_file() {
        extract(archive, run, &dir, &policy)?;
    }
    // A private extraction root protects archive members without scanning every file.
    policy.verifier().secure_dir(&dir)
        .map_err(|error| format!("unsafe cache entry {}: {error}; remove this entry or set FERROPY_CACHE_DIR to a private directory", dir.display()))?;
    let lease = checked.open(Path::new(hash).join(COMPLETE), File::options().read(true))?;
    lease.lock_shared()?;
    Ok((dir, lease))
}

fn extract(
    archive: &[u8],
    run: &Path,
    dir: &Path,
    policy: &Mistrust,
) -> Result<(), Box<dyn Error>> {
    let temporary = staging::create(run, policy)?;
    // Keep extracted archive permissions behind a private parent until publication.
    let contents = temporary.path().join("contents");
    ZipArchive::new(Cursor::new(archive))?.extract(&contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        fs::set_permissions(&contents, fs::Permissions::from_mode(0o700))?;
    }
    policy
        .verifier()
        .secure_dir(&contents)?
        .open(COMPLETE, File::options().write(true).create_new(true))?
        .write_all(MARKER)?;
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::rename(&contents, dir)?;
    Ok(())
}
