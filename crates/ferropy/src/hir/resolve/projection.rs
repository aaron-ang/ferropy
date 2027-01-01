//! Semantic queries for container item projections and attribute/item narrowing
//! checks, quarantining the `TypeDisplayDetails` return-type workaround.

use ruff_python_ast::{Expr, ExprAttribute, ExprSubscript};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{KnownClass, Type, TypeDetail, TypeDisplayDetails, UnionType};

use super::Context;
use crate::analysis::{self, aliases::InferredType, narrowing};
use crate::hir::span::{Offset, OffsetExt, Span, SpanExt};
use crate::rust_type::{self, RustType};

/// A built-in generic container kind whose type argument codegen queries.
#[derive(Clone, Copy)]
pub(crate) enum ContainerKind {
    List,
    Dict,
    Set,
    FrozenSet,
}

impl ContainerKind {
    fn known_class(self) -> KnownClass {
        match self {
            Self::List => KnownClass::List,
            Self::Dict => KnownClass::Dict,
            Self::Set => KnownClass::Set,
            Self::FrozenSet => KnownClass::FrozenSet,
        }
    }
}

/// Failure when resolving a container item or attribute projection.
pub(crate) enum ProjectionError {
    MissingType(Offset),
    Unsupported { range: Span, construct: String },
}

pub(crate) fn storage(ty: RustType) -> RustType {
    match ty {
        RustType::Optional(inner) => storage(*inner).optional(),
        ty if ty.is_numeric() => RustType::Number,
        ty => ty,
    }
}

/// Report whether a read as `inferred` takes every value of type `available`.
pub(crate) fn covers(inferred: RustType, available: RustType) -> bool {
    let inferred_storage = storage(inferred);
    // Every value that ty lets an item hold is one an iterable takes.
    inferred == RustType::Iterable || inferred_storage.join(storage(available)) == inferred_storage
}

/// Reject a read of `attr` at a type that only a test or an assignment before
/// it gave, since other code can change the attribute.
pub(crate) fn check_attribute(
    ctx: &Context<'_, '_>,
    attr: &ExprAttribute,
) -> Result<(), ProjectionError> {
    let held = analysis::attribute_types(ctx.model, attr);
    // `super()` has no members, and ty narrows no attribute of what a call gives.
    if held.is_empty() || takes(ctx, attr, &held) {
        return Ok(());
    }
    Err(ProjectionError::Unsupported {
        range: Span::from_text_range(attr.range()),
        construct: format!(
            "narrowing the attribute `{}`, which other code can change, without first \
             storing it in a local variable",
            attr.attr
        ),
    })
}

/// Reject the same reads where the code takes a value of any type from `expr`,
/// but ty gives another expression a type that depends on it, as for `type(expr)`.
pub(crate) fn check_origin(ctx: &Context<'_, '_>, expr: &Expr) -> Result<(), ProjectionError> {
    origins(expr).into_iter().try_for_each(|place| match place {
        Expr::Attribute(attr) => check_attribute(ctx, attr),
        // A slice gives a new container.
        Expr::Subscript(item) if !is_builtin_slice(ctx, item) => check_item(ctx, item),
        _ => Ok(()),
    })
}

/// Reject a read of `item` at a type that only a test or an assignment before
/// it gave.
pub(crate) fn check_item(
    ctx: &Context<'_, '_>,
    item: &ExprSubscript,
) -> Result<(), ProjectionError> {
    let held = held_items(ctx, &item.value, Some((item, true)))?;
    if held.is_empty() || takes(ctx, item, &held) {
        return Ok(());
    }
    Err(ProjectionError::Unsupported {
        range: Span::from_text_range(item.range()),
        construct: "narrowing a mutable container item without proving its current kind".to_owned(),
    })
}

pub(crate) fn mutable_item_type(
    ctx: &Context<'_, '_>,
    receiver: &Expr,
    container: RustType,
) -> Result<RustType, ProjectionError> {
    let item = match container {
        RustType::List => type_argument(ctx, receiver, ContainerKind::List, 0)?,
        RustType::Dict => type_argument(ctx, receiver, ContainerKind::Dict, 1)?,
        _ => unreachable!("only mutable builtin containers have item projections"),
    };
    // A union of lists, or of dicts, has no type argument of its own.
    if item == RustType::Value {
        return union_item_type(ctx, receiver, None, item);
    }
    Ok(item)
}

/// The type of the items that the members of `container` can give, or
/// `inferred` where ty does not tell.
pub(crate) fn union_item_type(
    ctx: &Context<'_, '_>,
    container: &Expr,
    item: Option<(&ExprSubscript, bool)>,
    inferred: RustType,
) -> Result<RustType, ProjectionError> {
    let items = held_items(ctx, container, item)?;
    if items.is_empty() {
        return Ok(inferred);
    }
    let env = ctx.model.program_environment();
    let item = UnionType::from_elements(ctx.model.db(), &env, items);
    Ok(storage(ctx.rust_type(item).unwrap_or(RustType::Value)))
}

pub(crate) fn dict_key_type(
    ctx: &Context<'_, '_>,
    receiver: &Expr,
) -> Result<RustType, ProjectionError> {
    type_argument(ctx, receiver, ContainerKind::Dict, 0)
}

pub(crate) fn type_argument(
    ctx: &Context<'_, '_>,
    receiver: &Expr,
    container: ContainerKind,
    position: usize,
) -> Result<RustType, ProjectionError> {
    let db = ctx.model.db();
    let env = ctx.model.program_environment();
    let ty = receiver
        .inferred_type(ctx.model)
        .ok_or_else(|| ProjectionError::MissingType(Offset::from_text_size(receiver.start())))?;
    // `P.kwargs` has the bound `dict[str, Any]`, but its values are tagged.
    if position == 1 && rust_type::is_param_spec_attribute(db, ty) {
        return Ok(RustType::Value);
    }
    let Some(specialization) = rust_type::specialization(db, &env, ty, container.known_class())
    else {
        return Ok(RustType::Value);
    };
    let item = specialization.types(db)[position];
    ctx.rust_type(item)
        .map_err(|error| ProjectionError::Unsupported {
            range: Span::from_text_range(receiver.range()),
            construct: format!("reading a mutable container item with {error}"),
        })
}

fn is_builtin_slice(ctx: &Context<'_, '_>, item: &ExprSubscript) -> bool {
    item.slice.is_slice_expr()
        || (matches!(
            ctx.ty(item.value.as_ref()),
            Ok(RustType::String | RustType::Bytes | RustType::List | RustType::Tuple)
        ) && ctx.ty(item.slice.as_ref()).ok() == Some(RustType::Slice))
}

// The expressions whose value `expr` can give, or put in a tuple.
fn origins(expr: &Expr) -> Vec<&Expr> {
    let parts: Vec<&Expr> = match expr {
        Expr::If(choice) => vec![&choice.body, &choice.orelse],
        Expr::BoolOp(operation) => operation.values.iter().collect(),
        Expr::Named(named) => vec![&named.value],
        Expr::Starred(starred) => vec![&starred.value],
        Expr::Tuple(tuple) => tuple.elts.iter().collect(),
        _ => return vec![expr],
    };
    parts.into_iter().flat_map(origins).collect()
}

// Report whether a read of `place` as the type that ty gives it takes every
// value of the types `held`. The Rust type of a container or an object leaves
// out its type arguments, so those types must agree too.
fn takes(ctx: &Context<'_, '_>, place: &impl InferredType, held: &[Type]) -> bool {
    let db = ctx.model.db();
    let env = ctx.model.program_environment();
    let Some(read) = place.inferred_type(ctx.model) else {
        return true;
    };
    let native = |ty: Type| ctx.rust_type(ty).unwrap_or(RustType::Value);
    // ty also tells which tests of its truth the value passed.
    let read: Vec<_> = rust_type::elements(db, read)
        .into_iter()
        .flat_map(|ty| match ty {
            Type::Intersection(both) => both.iter_positive(db).collect(),
            ty => vec![ty],
        })
        .collect();
    // A declared union can have aliases as elements, which a new union expands.
    let held = held.iter().flat_map(|&ty| rust_type::elements(db, ty));
    let held = UnionType::from_elements(db, &env, held);
    let held = rust_type::elements(db, held);
    held.iter().all(|&value| {
        read.iter().any(|&read| {
            value.is_assignable_to(db, &env, read)
                || covers(native(read), native(value))
                    && match native(read) {
                        RustType::Value
                        | RustType::Union(_)
                        | RustType::Tuple
                        | RustType::FrozenSet
                        | RustType::Class
                        | RustType::Callable(_) => false,
                        // A call converts the arguments as the function that it
                        // reads takes them, but trusts the type of the result.
                        RustType::Function => {
                            let [read, value] = [read, value]
                                .map(|ty| returned(&ty.display(db, &env).to_string_parts()));
                            read.is_some() && read == value
                        }
                        // These take values of one item type only.
                        ty @ (RustType::List | RustType::Dict | RustType::Set) => held
                            .iter()
                            .all(|&other| other == value || native(other) != ty),
                        // The object of `Self` has the class around the code.
                        RustType::Object(_) => matches!(read, Type::TypeVar(_)),
                        _ => true,
                    }
        })
    })
}

// The types that the items of the members of `container` have: what a list
// or a dict holds, or what an object's `__getitem__` declares. An assignment,
// or another call, can change the item after ty narrows it. A type variable
// stands for a type that only the reads of `item` tell.
fn held_items<'db>(
    ctx: &Context<'_, 'db>,
    container: &Expr,
    item: Option<(&ExprSubscript, bool)>,
) -> Result<Vec<Type<'db>>, ProjectionError> {
    let db = ctx.model.db();
    let env = ctx.model.program_environment();
    let ty = container
        .inferred_type(ctx.model)
        .ok_or_else(|| ProjectionError::MissingType(Offset::from_text_size(container.start())))?;
    let mut items = Vec::new();
    for member in rust_type::elements(db, ty) {
        let returned = ctx
            .classes
            .item_type(ctx.program, ctx.model, member, ctx.defining);
        if let Some((declared, generic)) = returned {
            match item {
                Some((item, true)) if generic => {
                    let suite = ctx.program.modules[ctx.module].parsed.suite();
                    items.extend(narrowing::item_types(ctx.model, suite, item));
                }
                _ => items.push(declared),
            }
            continue;
        }
        for (class, position) in [(KnownClass::List, 0), (KnownClass::Dict, 1)] {
            let found = rust_type::specialization(db, &env, member, class);
            items.extend(found.map(|found| found.types(db)[position]));
        }
    }
    Ok(items)
}

// What a function returns whose type ty shows as `shown`: the text of that type and the types
// that the text names, which tell classes of the same name apart. ty exposes the
// return type only in its text, such as `(int) -> str` or `def f(x: int) -> str`.
fn returned<'db>(shown: &TypeDisplayDetails<'db>) -> Option<(String, Vec<Type<'db>>)> {
    let mut depth = 0_u32;
    for (index, character) in shown.label.char_indices() {
        match character {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.checked_sub(1)?,
            // The text of a literal can hold brackets.
            '"' | '\'' => return None,
            _ if depth == 0 => {
                let Some(returns) = shown.label[index..].strip_prefix(" -> ") else {
                    continue;
                };
                // The arguments decide a type variable, and ty shortens long unions.
                if returns.contains('@') || returns.contains("...") {
                    return None;
                }
                let named = shown.targets.iter().zip(&shown.details);
                let named = named.filter_map(|(range, detail)| match detail {
                    TypeDetail::Type(ty) if range.start().to_usize() >= index => Some(*ty),
                    _ => None,
                });
                return Some((returns.to_owned(), named.collect()));
            }
            _ => {}
        }
    }
    None
}
