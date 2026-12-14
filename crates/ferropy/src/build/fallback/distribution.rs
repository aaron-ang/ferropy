//! Download, verify and unpack the `CPython` builds that the embedded
//! interpreter links, from python-build-standalone.
//!
//! Each build is pinned by URL and `SHA-256` in this file, so a download is
//! checked against ferropy's own record rather than one published beside it.
//! A build is cached under `<cache>/ferropy/python/<name>/`. Placing the
//! archive at `<cache>/ferropy/python/<name>.tar.zst` builds offline.

use std::{
    env,
    fmt::Write as _,
    fs::{self, File},
    io::{BufReader, Read as _},
    path::{Path, PathBuf},
    process::{self, Command},
};

use anyhow::{Context, Result, anyhow, bail};
use etcetera::BaseStrategy;
use ruff_python_ast::PythonVersion;
use ruzstd::decoding::StreamingDecoder;
use sha2::{Digest, Sha256};

/// The python-build-standalone release every build comes from.
const TAG: &str = "20261211";

struct Distribution {
    release: &'static str,
    target: &'static str,
    sha256: &'static str,
}

const DISTRIBUTIONS: &[Distribution] = &[
    Distribution {
        release: "3.11.18",
        target: "aarch64-unknown-linux-gnu",
        sha256: "7a88c01eb2d58b932c3df2153f24cbde9db50b8b6ca7f9a68d9e3687996697b4",
    },
    Distribution {
        release: "3.11.18",
        target: "x86_64-unknown-linux-gnu",
        sha256: "2263264102988130d615bfbd176729f5ef3eae5e8daa7301097624d5594f29ba",
    },
    Distribution {
        release: "3.12.16",
        target: "aarch64-unknown-linux-gnu",
        sha256: "b61108db5cfef3c5da6a087d1a6710d535d32ab979f30be7e5f348e277013b3a",
    },
    Distribution {
        release: "3.12.16",
        target: "x86_64-unknown-linux-gnu",
        sha256: "92d5f5b5020b6e55685ed5893cd5d8701ee948a4da940cfaac7f9532214dd861",
    },
    Distribution {
        release: "3.13.18",
        target: "aarch64-unknown-linux-gnu",
        sha256: "379741f8f934c5a2f9fb5c10797dad753d0fc6e3257411d62033a312a82691ae",
    },
    Distribution {
        release: "3.13.18",
        target: "x86_64-unknown-linux-gnu",
        sha256: "a87700b610229d34973e5ca5bb468d8b5efc3aa60073988b24d2b8105d54b276",
    },
    Distribution {
        release: "3.14.11",
        target: "aarch64-unknown-linux-gnu",
        sha256: "b3ef66d04de423f7d220ce347ade0a7b7fb87bb0b3a558df17c6e08ac5dcab72",
    },
    Distribution {
        release: "3.14.11",
        target: "x86_64-unknown-linux-gnu",
        sha256: "7a2881c52b5e32cdf73351a6ae1b3ff582df06ad247aba712bb01604c96ae37f",
    },
    Distribution {
        release: "3.15.3",
        target: "aarch64-unknown-linux-gnu",
        sha256: "0d949eb543a40d0ec6adac0afd9f12891cbc2ea695a638f9d5f98a22e9a9599e",
    },
    Distribution {
        release: "3.15.3",
        target: "x86_64-unknown-linux-gnu",
        sha256: "f253dfafb43860af50fdbeb6ae7148e918304ae2bc4d5134e8b6217e91df622a",
    },
];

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
    let target = target()?;
    let wanted = format!("{}.{}.", version.major, version.minor);
    let distribution = DISTRIBUTIONS
        .iter()
        .find(|d| d.target == target && d.release.starts_with(&wanted))
        .with_context(|| format!("no embedded interpreter for Python {version} on {target}"))?;
    let name = format!(
        "cpython-{}+{TAG}-{}-pgo+lto-full",
        distribution.release, distribution.target
    );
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
    let archive = cache.join(format!("{name}.tar.zst"));
    if !archive.is_file() {
        download(distribution, &name, &archive)?;
    }
    verify(&archive, distribution.sha256)?;
    unpack(&archive, &dir)
        .with_context(|| format!("cannot unpack {} into {}", archive.display(), dir.display()))?;
    Ok(python)
}

// The python-build-standalone name of the platform ferropy runs on, which
// programs are built for.
fn target() -> Result<&'static str> {
    match (env::consts::ARCH, env::consts::OS) {
        ("x86_64", "linux") => Ok("x86_64-unknown-linux-gnu"),
        ("aarch64", "linux") => Ok("aarch64-unknown-linux-gnu"),
        (arch, os) => bail!("the embedded interpreter does not support {arch} {os} yet"),
    }
}

fn cache_dir() -> Result<PathBuf> {
    let strategy = etcetera::choose_base_strategy()
        .map_err(|error| anyhow!("cannot find the cache directory: {error}"))?;
    Ok(strategy.cache_dir().join("ferropy").join("python"))
}

// curl ships with Linux, macOS and Windows, so ferropy needs no HTTP stack.
fn download(distribution: &Distribution, name: &str, archive: &Path) -> Result<()> {
    let url = format!(
        "https://github.com/astral-sh/python-build-standalone/releases/download/{TAG}/{}.tar.zst",
        name.replace('+', "%2B")
    );
    eprintln!("Downloading CPython {} from {url}", distribution.release);
    let temporary = archive.with_extension(format!("{}.tmp", process::id()));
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
    if !status.success() {
        fs::remove_file(&temporary).ok();
        bail!("cannot download {url}");
    }
    fs::rename(&temporary, archive).with_context(|| format!("cannot write {}", archive.display()))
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
// interrupted build never leaves a partial one.
fn unpack(archive: &Path, dir: &Path) -> Result<()> {
    let temporary = dir.with_extension(format!("{}.tmp", process::id()));
    fs::remove_dir_all(&temporary).ok();
    let file = BufReader::new(File::open(archive)?);
    let decoder = StreamingDecoder::new(file).map_err(|error| anyhow!("{error}"))?;
    let unpacked = tar::Archive::new(decoder)
        .unpack(&temporary)
        .and_then(|()| fs::write(temporary.join(".complete"), ""));
    if let Err(error) = unpacked {
        fs::remove_dir_all(&temporary).ok();
        return Err(error.into());
    }
    if !dir.join(".complete").is_file() {
        fs::remove_dir_all(dir).ok();
    }
    if let Err(error) = fs::rename(&temporary, dir) {
        fs::remove_dir_all(&temporary).ok();
        // Another build may have unpacked the same archive first.
        if !dir.join(".complete").is_file() {
            return Err(error.into());
        }
    }
    Ok(())
}
