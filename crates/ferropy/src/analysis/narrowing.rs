//! Work around gaps in how ty narrows a type variable.

use ruff_python_ast::Expr;
use ty_python_semantic::{SemanticModel, types::Type};

use crate::{
    analysis::{self, aliases::InferredType},
    rust_type,
    syntax::Unsupported,
};

/// Name the test that `value` is an instance of a class in `classes` that ty
/// can wrongly prove false.
///
/// Once code excludes `bool` or a literal from a type variable, ty also takes
/// the variable for no instance of a superclass: after `isinstance(x, bool)`
/// fails, it finds what `isinstance(x, int)` guards unreachable.
pub(crate) fn unproven(
    model: &SemanticModel,
    value: &Expr,
    classes: &[&Expr],
) -> Option<Unsupported> {
    let db = model.db();
    let environment = model.program_environment();
    let integers = classes
        .iter()
        .any(|class| analysis::builtin(model, class, "int"));
    let excludes = |ty: Type| {
        // ty exports only the positive elements of an intersection.
        let text = ty.display(db, &environment).to_string();
        rust_type::is_type_variable(db, ty)
            && text
                .split(" & ")
                .any(|element| integers && element == "~bool" || element.starts_with("~Literal["))
    };
    let gap = match value.inferred_type(model)? {
        Type::Union(union) => union.elements(db).iter().copied().any(excludes),
        ty => excludes(ty),
    };
    let construct =
        "`isinstance` test of a type variable after a test that excludes `bool` or a literal";
    gap.then(|| Unsupported::new(construct, false))
}

#[cfg(test)]
mod tests;
