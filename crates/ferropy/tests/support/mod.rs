// Each test crate uses only some of these helpers.
#![allow(dead_code)]

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use tempfile::TempDir;

// The directory that holds every test program. Its Cargo configuration
// redirects the generated packages' ferropy-runtime dependency, which names
// the release on crates.io, to this checkout, and keeps Cargo offline.
pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ferropy");
        let runtime = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("ferropy-runtime");
        fs::create_dir_all(root.join(".cargo")).unwrap();
        let runtime = toml::Value::String(runtime.to_str().unwrap().to_owned());
        fs::write(
            root.join(".cargo/config.toml"),
            format!("[net]\noffline = true\n\n[patch.crates-io]\nferropy-runtime = {{ path = {runtime} }}\n"),
        )
        .unwrap();
        root
    })
}

// A fresh directory for a test program.
pub fn tempdir() -> TempDir {
    tempfile::tempdir_in(root()).unwrap()
}

// A reusable directory for building programs, held until the slot is dropped.
// Each slot has its own Cargo target directory, so builds in different slots
// run in parallel. Reusing a slot keeps its compiled runtime and lets Cargo
// rebuild only the program.
pub struct Slot {
    pub dir: PathBuf,
    _lock: File,
}

impl Slot {
    pub fn acquire() -> Self {
        (0..)
            .find_map(|index| {
                let dir = root().join(format!("slot-{index}"));
                fs::create_dir_all(&dir).unwrap();
                let lock = File::create(dir.join(".lock")).unwrap();
                lock.try_lock().is_ok().then_some(Self { dir, _lock: lock })
            })
            .unwrap()
    }

    pub fn target(&self) -> PathBuf {
        self.dir.join("target")
    }

    // An empty directory in the slot. Its programs keep their package names
    // across tests, so the slot's target directory does not grow.
    pub fn fresh_dir(&self, name: &str) -> PathBuf {
        let dir = self.dir.join(name);
        fs::remove_dir_all(&dir).ok();
        fs::create_dir(&dir).unwrap();
        dir
    }
}

// Resolve the runtime's dependencies for the program `name` built in `dir`
// to the versions in the workspace lockfile, as the runtime's own tests do.
pub fn lock(dir: &Path, name: &str) {
    let package = dir.join(".ferropy").join(name);
    fs::create_dir_all(&package).unwrap();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    fs::copy(workspace, package.join("Cargo.lock")).unwrap();
}
