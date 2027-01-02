//! Closure capture resolution for nested functions.

use anyhow::{Result, anyhow};
use ruff_python_ast::{Expr, ExprName, StmtFunctionDef};
use ruff_text_size::Ranged;

use super::Context;
use crate::analysis::{self, closure};
use crate::hir::arena::NodeArena;
use crate::hir::decl::{self, HirFunction};
use crate::hir::span::{Offset, OffsetExt, SpanExt, Spanned};
use crate::program::FunctionRead;
use crate::rust_type::RustType;

pub(crate) use ferropy_hir::query::ResolvedCapture;

/// Resolve the free names captured by `nested` from the enclosing `chain`.
pub(crate) fn free_captures(
    ctx: &Context<'_, '_>,
    arena: &NodeArena<'_>,
    chain: &[&HirFunction],
    nested: &HirFunction,
) -> Result<Vec<ResolvedCapture>> {
    let parsed = &ctx.program.modules[ctx.module].parsed;
    let mut result = Vec::new();
    for free in closure::free_names(ctx.model, parsed, arena.function_def(nested.def)) {
        if ctx
            .program
            .names_class_statically(ctx.module, &Expr::Name(free.name.clone()))
        {
            continue;
        }
        let name = free.name.id.as_str();
        let binder_fn = chain
            .iter()
            .find(|outer| Some(outer.def.range().into_text_range()) == free.binder)
            .ok_or_else(|| {
                anyhow!(
                    "{}: capture from outside the enclosing functions",
                    ctx.location(Offset::from_text_size(Ranged::start(free.name)))
                )
            })?;
        let binder = arena.function_def(binder_fn.def);
        let binder_key = &binder_fn.key;
        let direct = ctx
            .program
            .function_read(ctx.module, &Expr::Name(free.name.clone()))
            == FunctionRead::Direct;
        if direct {
            result.push(ResolvedCapture::Sibling {
                binder_key: binder_key.clone(),
                name: name.to_owned(),
            });
            continue;
        }
        let ty = direct_capture_type(ctx, binder, free.name)?;
        result.push(ResolvedCapture::Direct {
            local: name.to_owned(),
            id: format!("{binder_key}.<locals>.{name}"),
            cell: closure::shared_with_functions(ctx.model, parsed, binder, name),
            ty,
        });
    }
    Ok(result)
}

/// Resolve the direct capture type when a sibling lookup falls back to a value capture.
pub(crate) fn fallback_direct_capture(
    ctx: &Context<'_, '_>,
    arena: &NodeArena<'_>,
    chain: &[&HirFunction],
    nested: &HirFunction,
    binder_key: &str,
    name: &str,
) -> Result<ResolvedCapture> {
    let parsed = &ctx.program.modules[ctx.module].parsed;
    let free = closure::free_names(ctx.model, parsed, arena.function_def(nested.def))
        .into_iter()
        .find(|free| free.name.id.as_str() == name)
        .ok_or_else(|| anyhow!("missing free name `{name}`"))?;
    let binder_fn = chain
        .iter()
        .find(|outer| outer.key == binder_key)
        .ok_or_else(|| anyhow!("missing enclosing function `{binder_key}`"))?;
    let binder = arena.function_def(binder_fn.def);
    let ty = direct_capture_type(ctx, binder, free.name)?;
    Ok(ResolvedCapture::Direct {
        local: name.to_owned(),
        id: format!("{binder_key}.<locals>.{name}"),
        cell: closure::shared_with_functions(ctx.model, parsed, binder, name),
        ty,
    })
}

fn direct_capture_type(
    ctx: &Context<'_, '_>,
    binder: &StmtFunctionDef,
    free_name: &ExprName,
) -> Result<RustType> {
    let name = free_name.id.as_str();
    // ty types a `Callable` parameter as a function, which only its annotation
    // gives a representation.
    let callable = binder
        .parameters
        .iter_non_variadic_params()
        .find(|param| param.name() == name)
        .and_then(|param| param.annotation())
        .filter(|annotation| analysis::callable_annotation(ctx.model, annotation).is_some());
    match callable {
        Some(annotation) => decl::annotation_type(ctx, annotation),
        None => ctx.ty(free_name),
    }
}
