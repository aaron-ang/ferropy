use std::{
    fs,
    hash::{DefaultHasher, Hash as _, Hasher as _},
    ops::Deref,
    path::{Path, PathBuf},
    sync::OnceLock,
    thread,
};

use backon::{BlockingRetryable as _, ExponentialBuilder};
use etcetera::BaseStrategy as _;
use fs_mistrust::Mistrust;
use tempfile::TempDir;

fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ferropy");
        #[cfg(unix)]
        let policy = Mistrust::builder()
            .ignore_environment()
            .trust_no_group_id()
            .build()
            .unwrap();
        #[cfg(not(unix))]
        let policy = Mistrust::builder().ignore_environment().build().unwrap();
        let verifier = policy.verifier();
        if verifier.clone().make_secure_dir(&root).is_ok() {
            return root;
        }
        // A shared checkout may have writable ancestors; keep reusable artifacts in the user's cache.
        let mut namespace = DefaultHasher::new();
        root.hash(&mut namespace);
        let root = etcetera::choose_base_strategy()
            .unwrap()
            .cache_dir()
            .join("ferropy-tests")
            .join(format!("{:016x}", namespace.finish()));
        verifier.make_secure_dir(&root).unwrap();
        root
    })
}

pub fn tempdir() -> TempDir {
    tempfile::tempdir_in(root()).unwrap()
}

pub fn cache() -> PathBuf {
    root().join("cache")
}

// The target directory every test build shares. Builds wait on Cargo's lock
// for it, but the runtime compiles once per profile.
pub fn target() -> PathBuf {
    root().join("target")
}

// An empty directory for the running test's programs, removed when the
// test passes and kept for inspection when it fails. Each test reuses its
// own directory across runs, so its package keeps its name and the shared
// target directory does not grow.
pub fn test_dir() -> TestDir {
    let test = thread::current().name().unwrap().replace("::", "-");
    let dir = root().join(env!("CARGO_CRATE_NAME")).join(test);
    fs::remove_dir_all(&dir).ok();
    fs::create_dir_all(&dir).unwrap();
    TestDir(dir)
}

// Windows reports this while another handle to a file forbids its removal.
const ERROR_SHARING_VIOLATION: i32 = 32;

// A test's directory, removed on drop unless the test is panicking. A
// failure to remove it fails the test, since it means the test left a
// process or file open. Windows can keep a file in use for a moment after
// the processes that used it exit, so there a file in use fails the test
// only if it stays so.
pub struct TestDir(PathBuf);

impl Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        if !thread::panicking() {
            (|| fs::remove_dir_all(&self.0))
                .retry(ExponentialBuilder::default())
                .when(|error| {
                    cfg!(windows) && error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
                })
                .call()
                .unwrap();
        }
    }
}
