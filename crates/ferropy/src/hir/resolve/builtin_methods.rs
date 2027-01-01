//! Built-in method overload and parameter semantic queries isolated from `codegen/`.

use std::collections::BTreeMap;

use ruff_db::parsed;
use ruff_python_ast::{Expr, ExprAttribute, ParameterWithDefault, StmtFunctionDef};
use ruff_text_size::Ranged;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{SemanticModel, types::ide_support};

use super::Context;
use crate::{
    analysis::{self, aliases::InferredType},
    rust_type::{self, RustType},
};

/// How a call can pass a built-in method's parameter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParameterKind {
    PositionalOnly,
    Positional,
}

/// A parameter that the declaration of a built-in method gives.
pub(crate) struct Declared {
    pub(crate) name: String,
    pub(crate) kind: ParameterKind,
    pub(crate) default: bool,
}

/// What the declarations of a built-in method say of its arguments.
pub(crate) struct Taken {
    /// The types of the arguments, by their number.
    pub(crate) types: BTreeMap<usize, Vec<RustType>>,
    pub(crate) parameters: Vec<Declared>,
}

/// The arguments that the method that `attr` reads takes, or `None` if a call
/// can pass any number of them or leave one out that `None` does not stand for.
pub(crate) fn argument_types(ctx: &Context<'_, '_>, attr: &ExprAttribute) -> Option<Taken> {
    let db = ctx.model.db();
    let mut declared = Vec::new();
    let mut types: BTreeMap<usize, Vec<RustType>> = BTreeMap::new();
    // Each overload is a definition of its own.
    for definition in ide_support::definitions_for_attribute(ctx.model, attr) {
        let definition = definition.definition()?;
        let DefinitionKind::Function(def) = definition.kind(db) else {
            return None;
        };
        let parsed = parsed::parsed_module(db, definition.python_file(db)).load(db);
        let model = SemanticModel::new(db, definition.program_file(db));
        let def = def.node(&parsed);
        // A declaration for other releases.
        if analysis::unreachable(&model, def.range()) {
            continue;
        }
        let parameters = positional(def)?;
        let taken: Vec<_> = parameters
            .iter()
            .map(|(_, parameter)| argument_type(ctx, &model, parameter))
            .collect();
        if parameters.len() >= declared.len() {
            declared = parameters
                .iter()
                .map(|(kind, parameter)| Declared {
                    name: parameter.name().to_string(),
                    kind: *kind,
                    default: parameter.default.is_some(),
                })
                .collect();
        }
        let required = parameters.iter().filter(|(_, one)| one.default.is_none());
        for count in required.count()..=taken.len() {
            let taken = &taken[..count];
            types
                .entry(count)
                .and_modify(|types| {
                    for (ty, other) in types.iter_mut().zip(taken) {
                        if ty != other {
                            *ty = RustType::Value;
                        }
                    }
                })
                .or_insert_with(|| taken.to_vec());
        }
    }
    (!types.is_empty()).then_some(Taken {
        types,
        parameters: declared,
    })
}

// The type that a method of a built-in type unboxes the argument for
// `parameter` to, which `model` declares. The method checks a value of any
// type that has no representation, such as an iterable.
fn argument_type(
    ctx: &Context<'_, '_>,
    model: &SemanticModel,
    parameter: &ParameterWithDefault,
) -> RustType {
    let annotation = parameter.parameter.annotation.as_deref();
    let ty = annotation.and_then(|annotation| annotation.inferred_type(model));
    let classes = ctx.program.classes.scope(None);
    let environment = ctx.model.program_environment();
    ty.and_then(|ty| rust_type::to_rust_type(model.db(), &environment, classes, ty).ok())
        .filter(|ty| !matches!(ty, RustType::Iterable | RustType::Generator))
        .unwrap_or(RustType::Value)
}

// The parameters of the method `def` after the object, each with how a call can
// pass it, or `None` if a call can pass any number of them, pass one only by
// name, or leave one out that `None` does not stand for.
fn positional(def: &StmtFunctionDef) -> Option<Vec<(ParameterKind, &ParameterWithDefault)>> {
    let parameters = &def.parameters;
    let collects = parameters.vararg.is_some() || parameters.kwarg.is_some();
    if collects || !parameters.kwonlyargs.is_empty() {
        return None;
    }
    let unnamed = parameters.posonlyargs.iter();
    let taken: Vec<_> = unnamed
        .map(|parameter| (ParameterKind::PositionalOnly, parameter))
        .chain(
            parameters
                .args
                .iter()
                .map(|one| (ParameterKind::Positional, one)),
        )
        .skip(1)
        .collect();
    let (_, skipped) = taken.split_last().unzip();
    let named = taken
        .iter()
        .any(|(kind, _)| *kind == ParameterKind::Positional);
    let stands = |(_, parameter): &(ParameterKind, &ParameterWithDefault)| {
        let default = parameter.default.as_deref();
        default.is_none_or(Expr::is_none_literal_expr)
    };
    (!named || skipped.is_none_or(|skipped: &[_]| skipped.iter().all(stands))).then_some(taken)
}
