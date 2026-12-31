//! Helpers that unit tests in several modules share. Integration tests
//! keep their own in `tests/support/`, since they cannot see these.

use std::{fs, path::Path};

use ruff_db::{
    parsed,
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{PythonVersion, Stmt};
use ty_python_semantic::{Db as _, SemanticModel};

use crate::analysis::{self, Purpose};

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

/// Call `use_module` with ty's model and the statements of the first of
/// `modules`, checked on Python 3.14 beside the others.
pub(crate) fn with_model<T>(
    modules: &[(&str, &str)],
    use_module: impl FnOnce(&SemanticModel, &[Stmt]) -> T,
) -> T {
    with_model_on(PythonVersion::PY314, modules, use_module)
}

/// Do what `with_model` does on Python `version`.
pub(crate) fn with_model_on<T>(
    version: PythonVersion,
    modules: &[(&str, &str)],
    use_module: impl FnOnce(&SemanticModel, &[Stmt]) -> T,
) -> T {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), modules);
    let path = directory.path().join(modules[0].0);
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, Some(version), Purpose::Inspect).unwrap();
    let model = SemanticModel::new(&db, db.program_file(file));
    let parsed = parsed::parsed_module(&db, model.python_file()).load(&db);
    use_module(&model, parsed.suite())
}
