//! Helpers that unit tests in several modules share. Integration tests
//! keep their own in `tests/support/`, since they cannot see these.

use std::{fs, path::Path};

use ruff_db::system::SystemPathBuf;

/// The canonical path of `tests/fixtures/<name>`.
pub(crate) fn fixture(name: &str) -> SystemPathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let path = dunce::canonicalize(path).expect("fixture exists");
    SystemPathBuf::from_path_buf(path).expect("fixture path is UTF-8")
}

/// Write each `(path, source)` module below `dir`.
pub(crate) fn write(dir: &Path, modules: &[(&str, &str)]) {
    for (path, source) in modules {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
}
