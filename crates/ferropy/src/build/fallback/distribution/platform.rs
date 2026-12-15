//! The `CPython` builds the embedded interpreter links on each platform.
//!
//! Each build is pinned by `SHA-256` here, so a download is checked against
//! ferropy's own record rather than one published beside it.

use std::env;

use anyhow::{Result, bail};
use ruff_python_ast::PythonVersion;

/// The python-build-standalone release every build comes from.
pub(super) const TAG: &str = "20261211";

/// A pinned `CPython` build.
pub(super) struct Distribution {
    /// The full `CPython` version.
    pub(super) release: &'static str,
    /// The python-build-standalone name of the platform it runs on.
    pub(super) target: &'static str,
    /// The `SHA-256` of its archive.
    pub(super) sha256: &'static str,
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

impl Distribution {
    /// The archive's name without its extension, unique per build.
    pub(super) fn name(&self) -> String {
        format!(
            "cpython-{}+{TAG}-{}-pgo+lto-full",
            self.release, self.target
        )
    }
}

/// Return the pinned build of `version` for the platform ferropy runs on,
/// which programs are built for.
pub(super) fn find(version: PythonVersion) -> Result<&'static Distribution> {
    let target = target()?;
    let wanted = format!("{}.{}.", version.major, version.minor);
    let Some(distribution) = DISTRIBUTIONS
        .iter()
        .find(|d| d.target == target && d.release.starts_with(&wanted))
    else {
        bail!("no embedded interpreter for Python {version} on {target}");
    };
    Ok(distribution)
}

fn target() -> Result<&'static str> {
    match (env::consts::ARCH, env::consts::OS) {
        ("x86_64", "linux") => Ok("x86_64-unknown-linux-gnu"),
        ("aarch64", "linux") => Ok("aarch64-unknown-linux-gnu"),
        (arch, os) => bail!("the embedded interpreter does not support {arch} {os} yet"),
    }
}
