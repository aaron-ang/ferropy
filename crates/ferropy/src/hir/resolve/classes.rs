//! Class, enum, and hook semantic queries isolated from `codegen/`.

use std::collections::HashSet;

use anyhow::{Result, anyhow};
use ruff_python_ast::{Expr, StmtFunctionDef};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{KnownClass, Type};

use super::{Context, Model};
use crate::analysis::{
    self,
    aliases::{self, InferredType},
    exceptions,
};
use crate::hir::nodes::ExprNode;
use crate::hir::span::{Offset, OffsetExt};

/// A built-in class or built-in exception class named by an expression.
pub(crate) enum BuiltinClass {
    Builtin(&'static str),
    Exception(&'static str),
}

/// The class of the program that `expr` is an instance of, or that it names
/// when the flag is set.
pub(crate) fn class_of<'e>(
    ctx: &Context<'_, '_>,
    expr: impl Into<ExprNode<'e>>,
) -> Result<Option<(usize, bool)>> {
    let expr = expr.into().as_ast();
    let ty = expr.inferred_type(ctx.model).ok_or_else(|| {
        anyhow!(
            "{}: missing type",
            ctx.location(Offset::from_text_size(expr.start()))
        )
    })?;
    // A value of a union with `Self` has the class that `rust_type` gives it,
    // also in a copy of the method for a subclass, which other members of
    // the union may not inherit from.
    let ty = aliases::expand(ctx.model.db(), ty);
    let enclosing = match ty {
        Type::Union(_) => ctx.defining.or(ctx.class),
        _ => ctx.class,
    };
    Ok(ctx.classes.exact(ctx.model, ty, enclosing))
}

/// Report whether `expr`'s inferred type is `type[T]` (`SubclassOf`).
pub(crate) fn is_subclass_of<'e>(ctx: &Context<'_, '_>, expr: impl Into<ExprNode<'e>>) -> bool {
    let expr = expr.into().as_ast();
    matches!(expr.inferred_type(ctx.model), Some(Type::SubclassOf(_)))
}

/// Report whether `function` can give the class of an enumeration.
pub(crate) fn may_hold_enum(
    ctx: &Context<'_, '_>,
    constructed: &HashSet<usize>,
    function: &Expr,
) -> bool {
    let has_constructed_enum = constructed
        .iter()
        .any(|&class| ctx.classes.entries[class].enumeration.is_some());
    if !has_constructed_enum {
        return false;
    }
    match function.inferred_type(ctx.model) {
        Some(Type::FunctionLiteral(_) | Type::BoundMethod(_)) => false,
        Some(Type::ClassLiteral(_)) => ctx.enumeration(function).is_some(),
        _ => true,
    }
}

/// Report whether the `__set_name__` that `def` in the body of the class at
/// `definer` declares takes the class at `owner` and a name. ty does not check
/// the call.
pub(crate) fn accepts_name(
    ctx: &Context<'_, '_>,
    definer: usize,
    def: &StmtFunctionDef,
    owner: usize,
) -> bool {
    let entry = |class: usize| {
        let entry = &ctx.classes.entries[class];
        (&ctx.program.modules[entry.module].model, entry.statement)
    };
    let (model, _) = entry(definer);
    let (db, environment) = (model.db(), model.program_environment());
    let (module, statement) = entry(owner);
    let given = [
        statement.inferred_type(module),
        Some(KnownClass::Str.to_instance(db, &environment)),
    ];
    let parameters = def
        .parameters
        .posonlyargs
        .iter()
        .chain(&def.parameters.args);
    parameters.skip(1).zip(given).all(|(parameter, given)| {
        given
            .zip(parameter.inferred_type(model))
            .is_some_and(|(given, taken)| given.is_assignable_to(db, &environment, taken))
    })
}

/// The built-in class or built-in exception that `expr` names in `model`.
pub(crate) fn builtin_class(model: &Model<'_>, expr: &Expr) -> Option<BuiltinClass> {
    let class = analysis::builtin_class(model, expr).or_else(|| {
        [("object", "Object"), ("type", "Type")]
            .into_iter()
            .find(|(python, _)| analysis::builtin(model, expr, python))
            .map(|(_, class)| class)
    });
    if let Some(class) = class {
        return Some(BuiltinClass::Builtin(class));
    }
    let line = exceptions::builtin_line(model, expr)?;
    Some(BuiltinClass::Exception(line[0]))
}
