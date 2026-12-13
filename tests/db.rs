use ferropy::db::TranspilerDb;
use ruff_db::files::system_path_to_file;
use ruff_db::system::SystemPathBuf;
use ruff_python_ast::PythonVersion;
use ty_python_semantic::Db as _;

fn fixture(name: &str) -> SystemPathBuf {
    let path = std::fs::canonicalize(format!("tests/fixtures/{name}")).expect("fixture exists");

    SystemPathBuf::from_path_buf(path).expect("fixture path is UTF-8")
}

fn diagnostics_for(name: &str) -> Vec<String> {
    let path = fixture(name);
    let src_root = path.parent().unwrap().to_path_buf();
    let db = TranspilerDb::new(src_root, PythonVersion::PY312).unwrap();
    let file = system_path_to_file(&db, &path).unwrap();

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
    TranspilerDb::new(SystemPathBuf::from("tests/fixtures"), PythonVersion::PY312).unwrap();
}
