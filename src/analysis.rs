use anyhow::Context;
use ruff_db::files::{File, system_path_to_file};
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_python_ast::{Expr, ExprCall, PythonVersion};
use ty_python_semantic::SemanticModel;

use crate::db::TranspilerDb;

pub(crate) fn open(path: &SystemPath) -> anyhow::Result<(TranspilerDb, File)> {
    let absolute = std::fs::canonicalize(path).with_context(|| format!("Cannot open {path}"))?;
    let path = SystemPathBuf::from_path_buf(absolute)
        .map_err(|path| anyhow::anyhow!("Path is not valid UTF-8: {}", path.display()))?;
    let src_root = path
        .parent()
        .context("Python file must have a parent directory")?
        .to_path_buf();
    let db = TranspilerDb::new(src_root, PythonVersion::PY312)?;
    let file = system_path_to_file(&db, &path).with_context(|| format!("Cannot open {path}"))?;
    Ok((db, file))
}

pub(crate) fn builtin(model: &SemanticModel, call: &ExprCall, expected: &str) -> bool {
    let Expr::Name(name) = call.func.as_ref() else {
        return false;
    };
    name.id == expected
        && model
            .reaching_definitions(name)
            .is_some_and(|defs| defs.definitions().is_empty() && !defs.identifies_all_bindings())
}
