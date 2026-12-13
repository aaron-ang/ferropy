use std::fs;

use ruff_db::system::SystemPathBuf;

pub fn fixture(name: &str) -> SystemPathBuf {
    let path = fs::canonicalize(format!("tests/fixtures/{name}")).expect("fixture exists");

    SystemPathBuf::from_path_buf(path).expect("fixture path is UTF-8")
}
