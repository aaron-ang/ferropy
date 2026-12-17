use ruff_db::files;
use ruff_db::system::SystemPathBuf;
use ruff_python_ast::PythonVersion;
use ty_python_semantic::{Db as _, PythonVersionSource, PythonVersionWithSource};

use super::TranspilerDb;
use crate::testing;

fn py312() -> PythonVersionWithSource {
    PythonVersionWithSource {
        version: PythonVersion::PY312,
        source: PythonVersionSource::Cli,
    }
}

fn diagnostics_for(name: &str) -> Vec<String> {
    let path = testing::fixture(name);
    let src_root = path.parent().unwrap().to_path_buf();
    let db = TranspilerDb::new(src_root, py312()).unwrap();
    let file = files::system_path_to_file(&db, &path).unwrap();

    db.check_file(file)
        .iter()
        .map(|diagnostic| diagnostic.id().to_string())
        .collect()
}

#[test]
fn well_typed_file_has_no_diagnostics() {
    assert_eq!(diagnostics_for("fib.py"), Vec::<String>::new());
}

#[test]
fn wrong_argument_type_is_reported() {
    assert_eq!(
        diagnostics_for("type_error.py"),
        vec!["invalid-argument-type"]
    );
}

#[test]
fn relative_source_root_is_supported() {
    TranspilerDb::new(SystemPathBuf::from("tests/fixtures"), py312()).unwrap();
}
