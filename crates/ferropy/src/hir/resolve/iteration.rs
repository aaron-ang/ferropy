//! Semantic queries for the iteration protocol and element type resolution.

use ruff_python_ast::Expr;
use ty_python_semantic::types::{KnownClass, Type};

use super::{Context, ordering};
use crate::analysis::{
    self,
    aliases::InferredType,
    enums::Enumeration,
    iterables::{self, Form},
};
use crate::hir::span::Span;
use crate::rust_type::RustType;

/// How an evaluated iterable starts a pass.
#[derive(Clone, Copy)]
pub(crate) enum IterKind<'e> {
    Range,
    /// The view that a method of a dict makes, where the value is the dict.
    View(&'e str),
    /// The items of a generator expression that its consumer iterates.
    Items,
    Typed(RustType, #[allow(dead_code)] Span),
}

/// The type that holds any argument an annotation admits, such as a `bool`
/// for `int`. An annotation never coerces the argument.
pub(crate) fn boundary(ty: RustType) -> RustType {
    match ty {
        // ty already expands float and complex annotations to numeric unions.
        RustType::Int => RustType::Number,
        RustType::Optional(inner) => boundary(*inner).optional(),
        other => other,
    }
}

pub(crate) fn form<'e>(ctx: &Context<'_, '_>, iterable: &'e Expr) -> Form<'e> {
    iterables::form(
        ctx.model,
        iterable,
        |value| ctx.ty(value).is_ok_and(|ty| ty == RustType::Dict),
        |value| ctx.enumeration(value).is_some(),
    )
}

/// The representation that holds every item of a pass over `iterable`.
pub(crate) fn item_type(ctx: &Context<'_, '_>, iterable: &Expr) -> RustType {
    let pairs = match iterable {
        Expr::Call(call) => ["enumerate", "zip"]
            .iter()
            .any(|name| analysis::builtin(ctx.model, &call.func, name)),
        _ => false,
    };
    if pairs || matches!(form(ctx, iterable), Form::View(_, "items")) {
        return RustType::Tuple;
    }
    item_types(ctx, iterable)
        .into_iter()
        .flatten()
        .map(|ty| ctx.rust_type(ty).map_or(RustType::Value, boundary))
        .reduce(RustType::join)
        .unwrap_or(RustType::Value)
}

/// The types of the items of a pass over `iterable`, where ty exposes them.
/// `filter` and `reversed` give items of the iterable that they read, and
/// `map` gives what its function returns.
pub(crate) fn item_types<'db>(ctx: &Context<'_, 'db>, iterable: &Expr) -> Option<Vec<Type<'db>>> {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
    match form(ctx, iterable) {
        Form::Range(_) => {
            return Some(vec![KnownClass::Int.to_instance(db, &environment)]);
        }
        Form::Generator(generator) => {
            return generator.elt.inferred_type(ctx.model).map(|ty| vec![ty]);
        }
        Form::Members(class) => return ctx.enumeration(class).map(Enumeration::types),
        Form::View(_, "items") => return None,
        Form::View(dict, method) => {
            let dict = dict.inferred_type(ctx.model)?;
            let index = usize::from(method == "values");
            return ordering::arguments(db, &environment, dict, &[KnownClass::Dict], index);
        }
        Form::Value => {}
    }
    if let Expr::Call(call) = iterable {
        let builtin = |name| analysis::builtin(ctx.model, &call.func, name);
        match call.arguments.args.as_ref() {
            [iterable] if builtin("reversed") => return item_types(ctx, iterable),
            [_, iterable] if builtin("filter") => return item_types(ctx, iterable),
            [function, _, ..] if builtin("map") => {
                return mapped_types(ctx, function);
            }
            _ => {}
        }
    }
    held_types(ctx, iterable.inferred_type(ctx.model)?)
}

/// The types of the items that a pass over a value of `ty` gives.
pub(crate) fn held_types<'db>(ctx: &Context<'_, 'db>, ty: Type<'db>) -> Option<Vec<Type<'db>>> {
    let db = ctx.model.db();
    let environment = ctx.model.program_environment();
    match ctx.rust_type(ty) {
        Ok(RustType::String) => Some(vec![KnownClass::Str.to_instance(db, &environment)]),
        Ok(RustType::Bytes) => Some(vec![KnownClass::Int.to_instance(db, &environment)]),
        _ => {
            let classes = [
                KnownClass::List,
                KnownClass::Tuple,
                KnownClass::Set,
                KnownClass::FrozenSet,
                KnownClass::Dict,
                KnownClass::GeneratorType,
                KnownClass::Generator,
                KnownClass::Iterator,
                KnownClass::Iterable,
            ];
            ordering::arguments(db, &environment, ty, &classes, 0)
        }
    }
}

// The types of what a function that `map` calls returns.
fn mapped_types<'db>(ctx: &Context<'_, 'db>, function: &Expr) -> Option<Vec<Type<'db>>> {
    if let Expr::Lambda(lambda) = function {
        return lambda.body.inferred_type(ctx.model).map(|ty| vec![ty]);
    }
    // ty does not expose what calling a builtin returns.
    let returns = [
        ("str", KnownClass::Str),
        ("repr", KnownClass::Str),
        ("int", KnownClass::Int),
        ("len", KnownClass::Int),
        ("float", KnownClass::Float),
    ];
    let class = returns
        .into_iter()
        .find(|(name, _)| analysis::builtin(ctx.model, function, name));
    match class {
        Some((_, class)) => {
            let environment = ctx.model.program_environment();
            Some(vec![class.to_instance(ctx.model.db(), &environment)])
        }
        None => ordering::returned_types(ctx, function),
    }
}
