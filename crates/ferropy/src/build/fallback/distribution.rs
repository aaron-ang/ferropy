//! Download, verify and unpack the `CPython` builds that the embedded
//! interpreter links, from python-build-standalone.
//!
//! A build is cached under `python/<name>/` in `FERROPY_CACHE_DIR`, or in
//! `ferropy` in the user's cache directory. Placing the archive at
//! `python/<name>.tar.zst` there builds offline.

mod platform;

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufReader, Read as _, Write as _},
    path::{self, Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use backon::{BlockingRetryable as _, ExponentialBuilder};
use etcetera::BaseStrategy;
use ruzstd::decoding::StreamingDecoder;
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempDir};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};

use self::platform::{Distribution, TAG};
use crate::{Release, build::package};

/// An unpacked `CPython` build.
pub(super) struct Python {
    /// The archive's name without its extension, unique per build.
    pub(super) name: String,
    /// The `python` directory, which holds `PYTHON.json`.
    pub(super) dir: PathBuf,
}

impl Python {
    /// Return what `read` makes of the file `name` with `extension` beside
    /// the build, which holds something that only the build and the source
    /// `code` decide. If the file is missing, or `read` rejects it, `write`
    /// makes its contents, which are stored for the next build.
    ///
    /// The file's name holds ferropy's version and a hash of `code`, as the
    /// host's crate directory does, so a changed ferropy writes a fresh one.
    ///
    /// The file reaches the disk before it is renamed into place, so neither
    /// a concurrent build nor a crash leaves a partial one, and each build
    /// writes the same contents. A file that cannot be read or written, as
    /// in a read-only cache, only costs time.
    ///
    /// # Errors
    ///
    /// Returns an error if `write` fails or `read` rejects what it returns.
    pub(super) fn cached<T>(
        &self,
        name: &str,
        extension: &str,
        code: &str,
        read: impl Fn(Vec<u8>) -> Option<T>,
        write: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<T> {
        let path = self.dir.with_file_name(format!(
            "{name}-{}-{:016x}.{extension}",
            env!("CARGO_PKG_VERSION"),
            package::fnv1a(code.as_bytes())
        ));
        if let Ok(bytes) = fs::read(&path)
            && let Some(value) = read(bytes)
        {
            return Ok(value);
        }
        let bytes = write()?;
        // Storing can fail, as on Windows when another process holds the
        // old file open. That leaves the old file: a copy that a concurrent
        // build stored, or one that `read` rejects, so a later build writes
        // it again. This build uses what `write` returned either way.
        let _ = NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))
            .and_then(|mut temporary| {
                temporary.write_all(&bytes)?;
                temporary.as_file().sync_all()?;
                Ok(temporary)
            })
            .and_then(|temporary| Ok(temporary.persist(&path)?));
        read(bytes)
            .with_context(|| format!("cannot read what ferropy wrote for {}", path.display()))
    }
}

/// Return the `CPython` build of `release` on this platform, downloading and
/// unpacking it on first use.
pub(super) fn fetch(release: Release) -> Result<Python> {
    let distribution = platform::find(release)?;
    let name = distribution.name();
    let cache = cache_dir(env::var_os("FERROPY_CACHE_DIR"))?;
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

// `variable` is `FERROPY_CACHE_DIR`, which replaces `ferropy` in the user's
// cache directory, as it does for the binaries' `run` directory.
fn cache_dir(variable: Option<OsString>) -> Result<PathBuf> {
    let root = match variable.filter(|dir| !dir.is_empty()) {
        Some(dir) => path::absolute(dir).context("cannot resolve FERROPY_CACHE_DIR")?,
        None => etcetera::choose_base_strategy()
            .map_err(|error| anyhow!("cannot find the cache directory: {error}"))?
            .cache_dir()
            .join("ferropy"),
    };
    Ok(root.join("python"))
}

// Retry, as CI runners now and then fail to resolve GitHub's name.
fn download(distribution: &Distribution, name: &str, archive: &Path) -> Result<()> {
    let url = format!(
        "https://github.com/astral-sh/python-build-standalone/releases/download/{TAG}/{}.tar.zst",
        name.replace('+', "%2B")
    );
    eprintln!("Downloading CPython {} from {url}", distribution.release);
    // ureq waits without limit by default. Bound connecting, TLS included,
    // by curl's default connect timeout. The system resolver bounds the
    // lookup before it.
    let agent = Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(300)))
        .build()
        .new_agent();
    let dir = archive.parent().unwrap_or(Path::new("."));
    // Use pip's 15-second socket timeout for each read. A stalled attempt
    // can retry without limiting the total duration of a slow download.
    let get = || download_attempt(&agent, &url, dir, Duration::from_secs(15));
    get.retry(ExponentialBuilder::default().with_max_times(2))
        .call()
        .with_context(|| format!("cannot download {url}"))?
        .persist(archive)
        .with_context(|| format!("cannot write {}", archive.display()))?;
    Ok(())
}

fn download_attempt(
    agent: &Agent,
    url: &str,
    dir: &Path,
    read_timeout: Duration,
) -> Result<NamedTempFile> {
    let mut temporary = NamedTempFile::new_in(dir)?;
    let mut response = agent
        .get(url)
        .config()
        .timeout_per_read(Some(read_timeout))
        .build()
        .call()?;
    io::copy(&mut response.body_mut().as_reader(), &mut temporary)?;
    Ok(temporary)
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
    let actual = hex::encode(hasher.finalize());
    if actual != expected {
        let removed = match fs::remove_file(archive) {
            Ok(()) => "it was deleted".to_owned(),
            Err(error) => format!("it could not be deleted: {error}"),
        };
        bail!(
            "{} has SHA-256 {actual}, not the pinned {expected}; {removed}",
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

#[cfg(test)]
mod tests;
