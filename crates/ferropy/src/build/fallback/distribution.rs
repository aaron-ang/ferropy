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
    io::{self, BufReader, Read as _},
    path::{self, Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use backon::{BlockingRetryable as _, ExponentialBuilder};
use etcetera::BaseStrategy;
use ruff_python_ast::PythonVersion;
use ruzstd::decoding::StreamingDecoder;
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempDir};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig},
};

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
    // by curl's default connect timeout, and leave the transfer free. The
    // system resolver bounds the lookup before it.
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
    let get = || -> Result<NamedTempFile> {
        let mut temporary = NamedTempFile::new_in(dir)?;
        let mut response = agent.get(&url).call()?;
        io::copy(&mut response.body_mut().as_reader(), &mut temporary)?;
        Ok(temporary)
    };
    get.retry(ExponentialBuilder::default().with_max_times(2))
        .call()
        .with_context(|| format!("cannot download {url}"))?
        .persist(archive)
        .with_context(|| format!("cannot write {}", archive.display()))?;
    Ok(())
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
mod tests {
    use std::{env, ffi::OsString, fs};

    use super::{cache_dir, verify};

    #[test]
    fn deletes_an_archive_with_another_hash() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("python.tar.zst");
        fs::write(&archive, "damaged").unwrap();
        let error = verify(&archive, "0").unwrap_err().to_string();
        assert!(error.ends_with("; it was deleted"), "{error}");
        assert!(!archive.exists());
    }

    #[test]
    fn caches_builds_in_ferropy_cache_dir() {
        let cache = cache_dir(Some(OsString::from("cache"))).unwrap();
        assert_eq!(
            cache,
            env::current_dir().unwrap().join("cache").join("python")
        );
    }

    #[test]
    fn caches_builds_in_the_user_cache_without_ferropy_cache_dir() {
        let unset = cache_dir(None).unwrap();
        assert!(unset.ends_with("ferropy/python"), "{}", unset.display());
        assert_eq!(cache_dir(Some(OsString::new())).unwrap(), unset);
    }
}
