//! Semantic queries for built-in exception classes, exception groups, and
//! re-raise group marking.

use ruff_python_ast::Expr;

use super::Context;
pub(crate) use crate::analysis::exceptions::is_group_method;
use crate::analysis::{aliases::InferredType, exceptions};
use crate::rust_type::RustType;

/// Report whether raising a value of `expr` (represented as `ty`) may raise an
/// exception group that needs a fresh `raised_anew` mark.
pub(crate) fn raised_anew(ctx: &Context<'_, '_>, expr: &Expr, ty: RustType) -> bool {
    match ty.receivers() {
        Some(receivers) => ctx
            .program
            .classes
            .concrete(receivers)
            .into_iter()
            .any(|class| ctx.classes.is_group(class)),
        None => expr
            .inferred_type(ctx.model)
            .is_none_or(|ty| exceptions::may_be_group(ctx.model, ty)),
    }
}

/// If `expr` names a built-in exception class, return its kind name and
/// whether it is an exception group class.
pub(crate) fn builtin_exception_kind(
    ctx: &Context<'_, '_>,
    expr: &Expr,
) -> Option<(&'static str, bool)> {
    let line = exceptions::builtin_line(ctx.model, expr)?;
    Some((line[0], exceptions::is_group(line[0])))
}

/// If `name` resolves (directly or through a first-party alias) to a built-in
/// exception class, return its kind name and whether an alias guard is needed.
pub(crate) fn resolve_builtin_exception_alias(
    ctx: &Context<'_, '_>,
    name: &Expr,
) -> Option<(&'static str, bool)> {
    let (module, class) = ctx.program.builtin_source(ctx.module, name)?;
    let line = exceptions::builtin_line(&ctx.program.modules[module].model, class)?;
    let needs_alias_guard = exceptions::builtin_line(ctx.model, name).is_none();
    Some((line[0], needs_alias_guard))
}
