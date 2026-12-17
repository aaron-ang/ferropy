use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    thread,
};

use tempfile::TempDir;

// The directory that holds every test program.
fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ferropy");
        fs::create_dir_all(&root).unwrap();
        root
    })
}

// A fresh directory for a test program.
pub fn tempdir() -> TempDir {
    tempfile::tempdir_in(root()).unwrap()
}

// The cache every test program unpacks into.
pub fn cache() -> PathBuf {
    root().join("cache")
}

// The target directory every test build shares. Builds wait on Cargo's lock
// for it, but the runtime compiles once per profile.
pub fn target() -> PathBuf {
    root().join("target")
}

// An empty directory for the running test's programs. Each test reuses its
// own directory across runs, so its package keeps its name and the shared
// target directory does not grow.
pub fn test_dir() -> PathBuf {
    let test = thread::current().name().unwrap().replace("::", "-");
    let dir = root().join(env!("CARGO_CRATE_NAME")).join(test);
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(&dir).unwrap();
    dir
}
