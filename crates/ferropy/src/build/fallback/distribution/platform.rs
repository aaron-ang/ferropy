//! The `CPython` builds the embedded interpreter links on each platform.
//!
//! Each build is pinned by `SHA-256` here, so a download is checked against
//! ferropy's own record rather than one published beside it.

use std::env;

use anyhow::{Result, bail};

use crate::Release;

/// The python-build-standalone release every build comes from.
pub(super) const TAG: &str = "20261211";

/// A pinned `CPython` build.
pub(super) struct Distribution {
    /// The full `CPython` version.
    pub(super) release: &'static str,
    /// Whether it is the free-threaded build.
    pub(super) free_threaded: bool,
    /// The python-build-standalone name of the platform it runs on.
    pub(super) target: &'static str,
    /// The `SHA-256` of its archive.
    pub(super) sha256: &'static str,
}

const PY311: &str = "3.11.18";
const PY312: &str = "3.12.16";
const PY313: &str = "3.13.18";
const PY314: &str = "3.14.11";
const PY315: &str = "3.15.3";

// PyO3 builds for no free-threaded release before 3.14, so 3.13 has only
// its default build.
const DISTRIBUTIONS: &[Distribution] = &[
    Distribution {
        release: PY311,
        free_threaded: false,
        target: "aarch64-apple-darwin",
        sha256: "dd1d40444b71242bf037443cea988be9a0414fc8dd536333396e7082119c9f99",
    },
    Distribution {
        release: PY311,
        free_threaded: false,
        target: "aarch64-unknown-linux-gnu",
        sha256: "7a88c01eb2d58b932c3df2153f24cbde9db50b8b6ca7f9a68d9e3687996697b4",
    },
    Distribution {
        release: PY311,
        free_threaded: false,
        target: "x86_64-apple-darwin",
        sha256: "3ab223b41b7b359a834981a3a1378e3f70667f5590c4c3eb5121e113beaa5dac",
    },
    Distribution {
        release: PY311,
        free_threaded: false,
        target: "x86_64-pc-windows-msvc",
        sha256: "66b85fe2c3bd196eb5ac83a2a7bdfebb0170a44c863f2b68341e21827f531306",
    },
    Distribution {
        release: PY311,
        free_threaded: false,
        target: "x86_64-unknown-linux-gnu",
        sha256: "2263264102988130d615bfbd176729f5ef3eae5e8daa7301097624d5594f29ba",
    },
    Distribution {
        release: PY312,
        free_threaded: false,
        target: "aarch64-apple-darwin",
        sha256: "f73a5f7fa8539ea11608d28a237081790b43395b6a74b4f293f4fcd9b69a9de7",
    },
    Distribution {
        release: PY312,
        free_threaded: false,
        target: "aarch64-unknown-linux-gnu",
        sha256: "b61108db5cfef3c5da6a087d1a6710d535d32ab979f30be7e5f348e277013b3a",
    },
    Distribution {
        release: PY312,
        free_threaded: false,
        target: "x86_64-apple-darwin",
        sha256: "f1124bd1f8a09b37674b8c1cf6f95a780d5bb9fb7e839a198f55789addb74605",
    },
    Distribution {
        release: PY312,
        free_threaded: false,
        target: "x86_64-pc-windows-msvc",
        sha256: "613f47f3b8b8631f705b31381b27ddfa53edd9c9b744b0fa50dc1bd9dd285016",
    },
    Distribution {
        release: PY312,
        free_threaded: false,
        target: "x86_64-unknown-linux-gnu",
        sha256: "92d5f5b5020b6e55685ed5893cd5d8701ee948a4da940cfaac7f9532214dd861",
    },
    Distribution {
        release: PY313,
        free_threaded: false,
        target: "aarch64-apple-darwin",
        sha256: "7fd2e4d0fee46ba2d4d4d26aae9259fb3934a6da412c6e8bb4978eec3fea486b",
    },
    Distribution {
        release: PY313,
        free_threaded: false,
        target: "aarch64-unknown-linux-gnu",
        sha256: "379741f8f934c5a2f9fb5c10797dad753d0fc6e3257411d62033a312a82691ae",
    },
    Distribution {
        release: PY313,
        free_threaded: false,
        target: "x86_64-apple-darwin",
        sha256: "0ac89dc5f62234ffb2108a2447056c1dd57814750f902b10451d37d729f5a0da",
    },
    Distribution {
        release: PY313,
        free_threaded: false,
        target: "x86_64-pc-windows-msvc",
        sha256: "f5feb3cf582a6f254e26b4accac6d234e09459b2e1be28af475d49016062d858",
    },
    Distribution {
        release: PY313,
        free_threaded: false,
        target: "x86_64-unknown-linux-gnu",
        sha256: "a87700b610229d34973e5ca5bb468d8b5efc3aa60073988b24d2b8105d54b276",
    },
    Distribution {
        release: PY314,
        free_threaded: false,
        target: "aarch64-apple-darwin",
        sha256: "c88fd7744ea4bed98844996d84e43656545c247fe708ee040fdc57e93acff07e",
    },
    Distribution {
        release: PY314,
        free_threaded: false,
        target: "aarch64-unknown-linux-gnu",
        sha256: "b3ef66d04de423f7d220ce347ade0a7b7fb87bb0b3a558df17c6e08ac5dcab72",
    },
    Distribution {
        release: PY314,
        free_threaded: false,
        target: "x86_64-apple-darwin",
        sha256: "ed1dc0d52ffa86d952ad58bf42b266b45d79808da6e21c3857b26c212ac7fcfe",
    },
    Distribution {
        release: PY314,
        free_threaded: false,
        target: "x86_64-pc-windows-msvc",
        sha256: "1c9cf6d699c967fc75d2af3184f760c30d19471470209201badd007c8bfb0620",
    },
    Distribution {
        release: PY314,
        free_threaded: false,
        target: "x86_64-unknown-linux-gnu",
        sha256: "7a2881c52b5e32cdf73351a6ae1b3ff582df06ad247aba712bb01604c96ae37f",
    },
    Distribution {
        release: PY314,
        free_threaded: true,
        target: "aarch64-apple-darwin",
        sha256: "28600ecdb6715794035c9e102b369bb11dc3119fc86f8b9bdd41d9d36d73c205",
    },
    Distribution {
        release: PY314,
        free_threaded: true,
        target: "aarch64-unknown-linux-gnu",
        sha256: "7325aeb383da7518fc4b7865593dc40a06e1d53cd6422910f57d47bfc12e094c",
    },
    Distribution {
        release: PY314,
        free_threaded: true,
        target: "x86_64-apple-darwin",
        sha256: "a2a84eef65d0051aa3459209aca6ec8b2fc2ca9cba6f017332cd9494730094b5",
    },
    Distribution {
        release: PY314,
        free_threaded: true,
        target: "x86_64-pc-windows-msvc",
        sha256: "9a88a8a1d9bc8467c038b09215dc95ab09a8d5c6a1c5ebb8a8f17d37d27293be",
    },
    Distribution {
        release: PY314,
        free_threaded: true,
        target: "x86_64-unknown-linux-gnu",
        sha256: "6b274a07b2a6fc7c2375e02fe255e330158a4dc76034bfb351e5c360762307aa",
    },
    Distribution {
        release: PY315,
        free_threaded: false,
        target: "aarch64-apple-darwin",
        sha256: "1f72a0f616a605b0fe01a8e21ff27b5973a7ba580f059940549c061e91488b0c",
    },
    Distribution {
        release: PY315,
        free_threaded: false,
        target: "aarch64-unknown-linux-gnu",
        sha256: "0d949eb543a40d0ec6adac0afd9f12891cbc2ea695a638f9d5f98a22e9a9599e",
    },
    Distribution {
        release: PY315,
        free_threaded: false,
        target: "x86_64-apple-darwin",
        sha256: "606f9617fbe97f86601cf4bb0fb886c96f68125a63c2b865095a9bc403c91bed",
    },
    Distribution {
        release: PY315,
        free_threaded: false,
        target: "x86_64-pc-windows-msvc",
        sha256: "a2d22fcd0dbfbd6659bab5da404486d9a235e0f14694c8ce474ea97aabad5bed",
    },
    Distribution {
        release: PY315,
        free_threaded: false,
        target: "x86_64-unknown-linux-gnu",
        sha256: "f253dfafb43860af50fdbeb6ae7148e918304ae2bc4d5134e8b6217e91df622a",
    },
    Distribution {
        release: PY315,
        free_threaded: true,
        target: "aarch64-apple-darwin",
        sha256: "ea11226d985700e4aab49492023fc904fb98a745e6415e7676f90c3a5880d4e1",
    },
    Distribution {
        release: PY315,
        free_threaded: true,
        target: "aarch64-unknown-linux-gnu",
        sha256: "b1b8e6fb6abff151010fe02e8270e59c78f07d444456fe7065082bb7da30fe3d",
    },
    Distribution {
        release: PY315,
        free_threaded: true,
        target: "x86_64-apple-darwin",
        sha256: "d47f6c04e2e8b946d0908f2cf8ce5d17f32a94aa70a1aabbb4437bd49c09dbd6",
    },
    Distribution {
        release: PY315,
        free_threaded: true,
        target: "x86_64-pc-windows-msvc",
        sha256: "13c65b1c83468867ef1302d79921d6a5c2924950ea61c28aabec1478d2a886f9",
    },
    Distribution {
        release: PY315,
        free_threaded: true,
        target: "x86_64-unknown-linux-gnu",
        sha256: "6e498c0defb54df428a088a2e85b59f6003c0eb1eb2e8ffbc1926c991471b8f2",
    },
];

impl Distribution {
    /// The archive's name without its extension, unique per build.
    pub(super) fn name(&self) -> String {
        let threading = if self.free_threaded {
            "freethreaded+"
        } else {
            ""
        };
        // python-build-standalone offers no `pgo+lto` build for Windows.
        let flavor = if self.target.ends_with("-windows-msvc") {
            "pgo-full"
        } else {
            "pgo+lto-full"
        };
        format!(
            "cpython-{}+{TAG}-{}-{threading}{flavor}",
            self.release, self.target
        )
    }
}

/// Return the pinned build of `release` for the platform ferropy runs on,
/// which programs are built for.
pub(super) fn find(release: Release) -> Result<&'static Distribution> {
    let target = target()?;
    let wanted = format!("{}.{}.", release.version.major, release.version.minor);
    let Some(distribution) = DISTRIBUTIONS.iter().find(|d| {
        d.target == target
            && d.release.starts_with(&wanted)
            && d.free_threaded == release.free_threaded
    }) else {
        bail!(
            "no embedded interpreter for Python {release} on {target}; pass --python-version \
             to choose another release"
        );
    };
    Ok(distribution)
}

fn target() -> Result<&'static str> {
    match (env::consts::ARCH, env::consts::OS) {
        ("x86_64", "linux") => Ok("x86_64-unknown-linux-gnu"),
        ("aarch64", "linux") => Ok("aarch64-unknown-linux-gnu"),
        ("x86_64", "macos") => Ok("x86_64-apple-darwin"),
        ("aarch64", "macos") => Ok("aarch64-apple-darwin"),
        ("x86_64", "windows") => Ok("x86_64-pc-windows-msvc"),
        (arch, os) => bail!("the embedded interpreter does not support {arch} {os} yet"),
    }
}
