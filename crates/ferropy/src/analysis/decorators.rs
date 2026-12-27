//! The decorators of a `def` that run when the `def` runs.

use ruff_python_ast::{Decorator, StmtFunctionDef};
use ty_python_semantic::SemanticModel;

use crate::analysis;

/// The `typing` functions that return the function or class they decorate
/// unchanged. Their only effect is a marker attribute, which no program reads.
const MARKERS: &[&str] = &["final", "override"];

/// The decorators of `def` that run when it is defined, in source order.
pub(crate) fn running<'a>(model: &SemanticModel, def: &'a StmtFunctionDef) -> Vec<&'a Decorator> {
    def.decorator_list
        .iter()
        .filter(|decorator| !analysis::typing_function(model, &decorator.expression, MARKERS))
        .collect()
}
