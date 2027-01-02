//! Type and expression semantic queries isolated from `codegen/`.

use std::collections::HashSet;

use anyhow::{Result, bail};
use ruff_python_ast::{Expr, ExprCall, StmtFunctionDef};
use ty_python_semantic::types::Type;

use super::Context;
use crate::analysis::{aliases::InferredType, class_patterns, dynamic::Uses, exceptions};
use crate::hir::dunder::Dunder;
use crate::hir::span::{Span, SpanExt};
use crate::rust_type::{self, Receivers, RustType, Union};

/// What an annotation admits when its native representation holds other values too.
#[derive(Clone)]
pub(crate) enum Admitted {
    /// A `float`, or a number that stands for one.
    Real,
    /// Instances of these classes.
    Classes(Vec<AdmittedClass>),
}

/// A class entry admitted by an annotation check.
#[derive(Clone)]
pub(crate) enum AdmittedClass {
    Builtin(&'static str),
    DictViews,
    Callable(Vec<usize>),
    Future { task: bool },
    Program(usize),
    Exception(&'static str),
}

pub(crate) fn admitted(ctx: &Context<'_, '_>, annotation: &Expr) -> Option<Admitted> {
    admitted_type(ctx, annotation.inferred_type(ctx.model)?)
}

/// What `node`'s inferred type admits when `None` is excluded from it.
pub(crate) fn admitted_excluding_none(
    ctx: &Context<'_, '_>,
    node: &impl InferredType,
) -> Option<Admitted> {
    let ty = node.inferred_type(ctx.model)?;
    let parts = rust_type::elements(ctx.model.db(), ty);
    let has_none = parts
        .into_iter()
        .map(|part| ctx.rust_type(part))
        .any(|part| part.is_ok_and(|part| part == RustType::None));
    if has_none {
        return None;
    }
    admitted_type(ctx, ty)
}

/// The target type and admitted classes for a dynamically typed (`Any`) expression use.
pub(crate) fn dynamic_target<'db>(
    ctx: &Context<'_, 'db>,
    uses: &Uses<'db>,
    range: Span,
) -> Result<Option<(RustType, Option<Admitted>)>> {
    let Some(&Some(target)) = uses.get(&range.into_text_range()) else {
        return Ok(None);
    };
    let admitted = admitted_type(ctx, target);
    Ok(Some((ctx.rust_type(target)?, admitted)))
}

/// The Rust type and admitted classes of a class attribute's held type.
pub(crate) fn held_attribute_type(
    ctx: &Context<'_, '_>,
    concrete: usize,
    name: &str,
) -> Result<(RustType, Option<Admitted>)> {
    let held = class_patterns::held_type(ctx.program, ctx.classes, concrete, name);
    let Some(held) = held else {
        bail!("the attribute `{name}` has no type");
    };
    let scope = ctx.program.classes.scope(Some(concrete));
    let environment = ctx.model.program_environment();
    let ty = rust_type::to_rust_type(ctx.model.db(), &environment, scope, held)?;
    let admitted = admitted_type(ctx, held);
    Ok((ty, admitted))
}

/// The representations of the types of a fold's result, or `None` when one has none.
pub(crate) fn fold_kinds(ctx: &Context<'_, '_>, call: &ExprCall) -> Option<Vec<RustType>> {
    let elements = match call.inferred_type(ctx.model)? {
        Type::Union(union) => union.elements(ctx.model.db()).to_vec(),
        ty => vec![ty],
    };
    let mut kinds = Vec::new();
    for element in elements {
        let kind = ctx.rust_type(element).ok()?;
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    Some(kinds)
}

/// Report whether `def`'s return annotation includes `None`.
pub(crate) fn returns_none(ctx: &Context<'_, '_>, def: &StmtFunctionDef) -> bool {
    let db = ctx.model.db();
    let Some(ty) = def
        .returns
        .as_deref()
        .and_then(|annotation| annotation.inferred_type(ctx.model))
    else {
        return false;
    };
    match ty {
        Type::Union(union) => union.elements(db).iter().any(|item| item.is_none(db)),
        _ => ty.is_none(db),
    }
}

/// The classes of the objects among the members of the union type of `expr`.
pub(crate) fn member_objects(ctx: &Context<'_, '_>, expr: &Expr) -> Option<Receivers> {
    let members = rust_type::elements(ctx.model.db(), expr.inferred_type(ctx.model)?);
    let classes: Vec<_> = members
        .into_iter()
        .filter_map(|member| match ctx.rust_type(member) {
            Ok(RustType::Object(class)) => Some(class),
            _ => None,
        })
        .collect();
    if classes.is_empty() {
        return None;
    }
    Some(match rust_type::of_classes(classes) {
        RustType::Object(class) => Receivers::Union(Union::intern(vec![class])),
        RustType::Union(union) => Receivers::Union(union),
        _ => unreachable!("classes make an object or a union"),
    })
}

/// Report whether `expr`'s inferred type is a `FunctionLiteral`.
pub(crate) fn is_function_literal(ctx: &Context<'_, '_>, expr: &Expr) -> bool {
    matches!(
        expr.inferred_type(ctx.model),
        Some(Type::FunctionLiteral(_))
    )
}

fn admitted_type<'db>(ctx: &Context<'_, 'db>, ty: Type<'db>) -> Option<Admitted> {
    let parts = rust_type::elements(ctx.model.db(), ty);
    let mut kinds = HashSet::new();
    let mut classes = Vec::new();
    let mut narrow = false;
    for part in parts {
        let kind = ctx.rust_type(part).ok()?;
        match kind {
            RustType::Bool => classes.push(AdmittedClass::Builtin("Bool")),
            RustType::Int => classes.push(AdmittedClass::Builtin("Int")),
            RustType::F64 => classes.push(AdmittedClass::Builtin("Float")),
            RustType::Complex => classes.push(AdmittedClass::Builtin("Complex")),
            RustType::String => classes.push(AdmittedClass::Builtin("Str")),
            RustType::Bytes => classes.push(AdmittedClass::Builtin("Bytes")),
            RustType::List => classes.push(AdmittedClass::Builtin("List")),
            RustType::Dict => classes.push(AdmittedClass::Builtin("Dict")),
            RustType::Tuple => classes.push(AdmittedClass::Builtin("Tuple")),
            RustType::Set => classes.push(AdmittedClass::Builtin("Set")),
            RustType::FrozenSet => classes.push(AdmittedClass::Builtin("FrozenSet")),
            RustType::Slice => classes.push(AdmittedClass::Builtin("Slice")),
            RustType::Range => classes.push(AdmittedClass::Builtin("Range")),
            RustType::DictView => classes.push(AdmittedClass::DictViews),
            RustType::None => classes.push(AdmittedClass::Builtin("NoneType")),
            RustType::Function | RustType::Callable(_) => {
                let callable = (0..ctx.classes.entries.len())
                    .filter(|&class| ctx.classes.defined(class, Dunder::Call).is_some())
                    .collect();
                classes.push(AdmittedClass::Callable(callable));
            }
            RustType::Class => classes.push(AdmittedClass::Builtin("Type")),
            RustType::Coroutine => classes.push(AdmittedClass::Builtin("Coroutine")),
            RustType::AsyncGenerator => classes.push(AdmittedClass::Builtin("AsyncGenerator")),
            RustType::Future => {
                let environment = ctx.model.program_environment();
                let task = rust_type::future(ctx.model.db(), &environment, part) == Some("Task");
                narrow |= task;
                classes.push(AdmittedClass::Future { task });
            }
            RustType::WeakRef => classes.push(AdmittedClass::Builtin("WeakRef")),
            RustType::Object(class) => classes.push(AdmittedClass::Program(class.index)),
            RustType::Union(union) => {
                narrow = true;
                for class in &union.members {
                    classes.push(AdmittedClass::Program(class.index));
                }
            }
            RustType::Exception => {
                let name = exceptions::nearest(ctx.model, part)?;
                narrow |= name != "BaseException";
                // No value has a class that the runtime lacks.
                if exceptions::missing(name).is_some() {
                    kinds.insert(kind);
                    continue;
                }
                classes.push(AdmittedClass::Exception(name));
            }
            // Any value, or one of a type variable.
            RustType::Value
            | RustType::Number
            | RustType::Optional(_)
            | RustType::Generator
            | RustType::Iterable => return None,
        }
        if kind != RustType::None {
            kinds.insert(kind);
        }
    }
    if kinds.iter().all(|kind| kind.is_numeric()) && kinds.contains(&RustType::F64) {
        return (!kinds.contains(&RustType::Complex)).then_some(Admitted::Real);
    }
    (narrow || kinds.len() > 1).then_some(Admitted::Classes(classes))
}
