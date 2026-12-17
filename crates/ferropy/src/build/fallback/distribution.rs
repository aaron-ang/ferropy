//! Download, verify and unpack the `CPython` builds that the embedded
//! interpreter links, from python-build-standalone.
//!
//! A build is cached under `<cache>/ferropy/python/<name>/`. Placing the
//! archive at `<cache>/ferropy/python/<name>.tar.zst` builds offline.

mod platform;

use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{BufReader, Read as _},
    path::{Path, PathBuf},
    process::{self, Command},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use etcetera::BaseStrategy;
use ruff_python_ast::PythonVersion;
use ruzstd::decoding::StreamingDecoder;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use self::platform::{Distribution, TAG};

/// An unpacked `CPython` build.
pub(super) struct Python {
    /// The archive's name without its extension, unique per build.
    pub(super) name: String,
    /// The `python` directory, which holds `PYTHON.json`.
    pub(super) dir: PathBuf,
}

/// Return the `CPython` build for `version` on this platform, downloading and
/// unpacking it on first use.
pub(super) fn fetch(version: PythonVersion) -> Result<Python> {
    let distribution = platform::find(version)?;
    let name = distribution.name();
    let cache = cache_dir()?;
    let dir = cache.join(&name);
    let python = Python {
        dir: dir.join("python"),
        name: name.clone(),
    };
    if dir.join(".complete").is_file() {
        return Ok(python);
    }
    fs::create_dir_all(&cache).with_context(|| format!("cannot create {}", cache.display()))?;
    // Concurrent builds wait for the first to install the build, so none
    // replaces a file or directory that another reads.
    let lock = cache.join(format!("{name}.lock"));
    let _lock = File::create(&lock)
        .and_then(|file| file.lock().map(|()| file))
        .with_context(|| format!("cannot lock {}", lock.display()))?;
    if dir.join(".complete").is_file() {
        return Ok(python);
    }
    let archive = cache.join(format!("{name}.tar.zst"));
    if !archive.is_file() {
        download(distribution, &name, &archive)?;
    }
    verify(&archive, distribution.sha256)?;
    unpack(&archive, &dir)
        .with_context(|| format!("cannot unpack {} into {}", archive.display(), dir.display()))?;
    Ok(python)
}

fn cache_dir() -> Result<PathBuf> {
    let strategy = etcetera::choose_base_strategy()
        .map_err(|error| anyhow!("cannot find the cache directory: {error}"))?;
    Ok(strategy.cache_dir().join("ferropy").join("python"))
}

// curl ships with Linux, macOS and Windows, so ferropy needs no HTTP stack.
// Only curl 7.71 and later retry DNS failures, which CI runners hit now and
// then, so ferropy runs curl up to three times, a second apart.
fn download(distribution: &Distribution, name: &str, archive: &Path) -> Result<()> {
    const ATTEMPTS: u32 = 3;
    let url = format!(
        "https://github.com/astral-sh/python-build-standalone/releases/download/{TAG}/{}.tar.zst",
        name.replace('+', "%2B")
    );
    eprintln!("Downloading CPython {} from {url}", distribution.release);
    let temporary = archive.with_extension(format!("{}.tmp", process::id()));
    for attempt in 1..=ATTEMPTS {
        let status = Command::new("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--output",
            ])
            .arg(&temporary)
            .arg(&url)
            .status()
            .map_err(|error| anyhow!("cannot run curl to download {url}: {error}"))?;
        if status.success() {
            return fs::rename(&temporary, archive)
                .with_context(|| format!("cannot write {}", archive.display()));
        }
        if attempt < ATTEMPTS {
            thread::sleep(Duration::from_secs(1));
        }
    }
    fs::remove_file(&temporary).ok();
    bail!("cannot download {url}");
}

fn verify(archive: &Path, expected: &str) -> Result<()> {
    let mut file =
        File::open(archive).with_context(|| format!("cannot read {}", archive.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("cannot read {}", archive.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let actual = hasher
        .finalize()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
    if actual != expected {
        fs::remove_file(archive).ok();
        bail!(
            "{} has SHA-256 {actual}, not the pinned {expected}; it was deleted",
            archive.display()
        );
    }
    Ok(())
}

// Unpack beside the final directory, then rename it into place, so an
// interrupted build never leaves a partial one. A directory without the
// marker, which an older or emptied cache leaves, is replaced.
fn unpack(archive: &Path, dir: &Path) -> Result<()> {
    let temporary = TempDir::new_in(dir.parent().unwrap_or(Path::new(".")))?;
    let file = BufReader::new(File::open(archive)?);
    let decoder = StreamingDecoder::new(file).map_err(|error| anyhow!("{error}"))?;
    tar::Archive::new(decoder).unpack(temporary.path())?;
    fs::write(temporary.path().join(".complete"), "")?;
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::rename(temporary.path(), dir)?;
    let _ = temporary.keep();
    Ok(())
}
