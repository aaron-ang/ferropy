//! Helpers that unit tests in several modules share. Integration tests
//! keep their own in `tests/support/`, since they cannot see these.

use std::{fs, path::Path};

use pep508_rs::MarkerEnvironment;
use ruff_db::{
    parsed,
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{
    Expr, ExprName, PythonVersion, Stmt, StmtReturn,
    visitor::{self, Visitor},
};
use serde_json::json;
use ty_python_semantic::{Db as _, SemanticModel};

use crate::analysis::{self, Purpose, aliases::InferredType};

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

/// The type that ty gives the last read of `name` in `source`.
pub(crate) fn last_read(source: &str, name: &str) -> String {
    struct Reads<'n>(&'n str, Option<ExprName>);
    impl<'a> Visitor<'a> for Reads<'_> {
        fn visit_expr(&mut self, expr: &'a Expr) {
            if let Expr::Name(read) = expr
                && read.ctx.is_load()
                && read.id == self.0
            {
                self.1 = Some(read.clone());
            }
            visitor::walk_expr(self, expr);
        }
    }
    with_model(&[("input.py", source)], |model, body| {
        let mut reads = Reads(name, None);
        reads.visit_body(body);
        display(model, &reads.1.expect("the source reads the name"))
    })
}

/// The type that ty gives the value of the last statement of the last function
/// in `source`.
pub(crate) fn last_value(source: &str) -> String {
    last_value_beside(source, &[])
}

/// Do what `last_value` does with the modules `others` beside `source`.
pub(crate) fn last_value_beside(source: &str, others: &[(&str, &str)]) -> String {
    let modules = [&[("input.py", source)], others].concat();
    with_model(&modules, |model, body| {
        let Some(Stmt::FunctionDef(function)) = body.last() else {
            panic!("the source must end with a function");
        };
        let Some(Stmt::Return(StmtReturn {
            value: Some(value), ..
        })) = function.body.last()
        else {
            panic!("the function must end with a `return` of a value");
        };
        display(model, value.as_ref())
    })
}

/// The names of the rules that ty reports for `source`.
pub(crate) fn diagnostics(source: &str) -> Vec<String> {
    with_model(&[("input.py", source)], |model, _| {
        let diagnostics = model.db().check_file(model.file());
        diagnostics
            .iter()
            .map(|diagnostic| diagnostic.id().to_string())
            .collect()
    })
}

fn display(model: &SemanticModel, expr: &impl InferredType) -> String {
    let ty = expr.inferred_type(model).expect("ty types the expression");
    ty.display(model.db(), &model.program_environment())
        .to_string()
}

/// The marker environment of `CPython` 3.14 on `x86_64` Linux.
pub(crate) fn markers() -> MarkerEnvironment {
    serde_json::from_value(json!({
        "implementation_name": "cpython",
        "implementation_version": "3.14.0",
        "os_name": "posix",
        "platform_machine": "x86_64",
        "platform_python_implementation": "CPython",
        "platform_release": "",
        "platform_system": "Linux",
        "platform_version": "",
        "python_full_version": "3.14.0",
        "python_version": "3.14",
        "sys_platform": "linux",
    }))
    .unwrap()
}
