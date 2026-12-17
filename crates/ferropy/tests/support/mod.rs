// Each test crate uses only some of these helpers.
#![allow(dead_code, unused_imports)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    thread,
};

use tempfile::TempDir;

mod cpython;
mod process;

pub use cpython::cpython;
pub use process::{Outcome, exe, run_within, stdout, text_mode};

// The directory that holds every test program.
pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ferropy");
        fs::create_dir_all(&root).unwrap();
        root
    })
}

// The CLI in `dir`, writing the runtime to and building into the shared
// target directory. Builds stay offline, with the versions pinned by `lock`.
pub fn ferropy(dir: &Path) -> Command {
    let mut ferropy = Command::new(env!("CARGO_BIN_EXE_ferropy"));
    ferropy
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target())
        .env("CARGO_NET_OFFLINE", "true");
    ferropy
}

// A fresh directory for a test program.
pub fn tempdir() -> TempDir {
    tempfile::tempdir_in(root()).unwrap()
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

// The lines of a concise report other than its fallback notes, which
// follow each position with `info[fallback]`.
pub fn errors(report: &str) -> String {
    report
        .lines()
        .filter(|line| {
            !line
                .split_once(": ")
                .is_some_and(|(_, rest)| rest.starts_with("info[fallback] "))
        })
        .flat_map(|line| [line, "\n"])
        .collect()
}

// Resolve the runtime's dependencies for the program `name` built in `dir`
// to the versions in the workspace lockfile, as the runtime's own tests do.
pub fn lock(dir: &Path, name: &str) {
    let package = dir.join(".ferropy").join(name);
    fs::create_dir_all(&package).unwrap();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    fs::copy(workspace, package.join("Cargo.lock")).unwrap();
}
