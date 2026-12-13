//! File loading, builtin resolution and reachability shared by analysis and emission.

use std::fs;

use anyhow::{Context, Result, anyhow};
use ruff_db::files::{self, File};
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_python_ast::{Expr, ExprCall, PythonVersion};
use ruff_text_size::TextRange;
use ty_python_semantic::{SemanticModel, types::ide_support};

use crate::db::TranspilerDb;
use crate::python_version;

/// How the loaded file will be used.
#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    /// Report types for any Python release ty accepts.
    Inspect,
    /// Generate a program, which needs a release the runtime reproduces.
    Emit,
}

pub(crate) fn open(
    path: &SystemPath,
    requested: Option<PythonVersion>,
    purpose: Purpose,
) -> Result<(TranspilerDb, File)> {
    let absolute = fs::canonicalize(path).with_context(|| format!("Cannot open {path}"))?;
    let path = SystemPathBuf::from_path_buf(absolute)
        .map_err(|path| anyhow!("Path is not valid UTF-8: {}", path.display()))?;
    let src_root = path
        .parent()
        .context("Python file must have a parent directory")?
        .to_path_buf();
    let target = python_version::resolve(&path, requested)?;
    let python = match purpose {
        Purpose::Inspect => target.python,
        Purpose::Emit => target.supported()?,
    };
    let db = TranspilerDb::new(src_root, python)?;
    let file =
        files::system_path_to_file(&db, &path).with_context(|| format!("Cannot open {path}"))?;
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

// ty proves this code never runs for the checked release, for example after
// `return` or in a branch that narrowing rules out. CPython never runs it either.
pub(crate) fn unreachable(model: &SemanticModel, range: TextRange) -> bool {
    ide_support::unreachable_ranges(model.db(), model.program_file())
        .iter()
        .any(|unreachable| unreachable.range.contains_range(range))
}
