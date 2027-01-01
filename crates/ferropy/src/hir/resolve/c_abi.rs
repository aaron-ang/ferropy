//! C ABI annotation classification isolated from `codegen/`.

use ruff_python_ast::{Expr, Operator};
use ty_python_semantic::{
    SemanticModel,
    types::{SpecialFormType, Type as InferredKind},
};

use crate::analysis::{self, aliases::InferredType};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scalar {
    Float,
    Bool,
    Int,
    Str,
}

/// A builtin annotation, or one of them with `None`.
#[derive(Clone, Copy)]
pub(crate) struct AbiType {
    pub(crate) scalar: Scalar,
    pub(crate) optional: bool,
}

pub(crate) fn annotation_type(model: &SemanticModel, annotation: &Expr) -> Option<AbiType> {
    if let Some(scalar) = scalar(model, annotation) {
        return Some(AbiType {
            scalar,
            optional: false,
        });
    }
    let scalar = scalar(model, optional_member(model, annotation)?)?;
    Some(AbiType {
        scalar,
        optional: true,
    })
}

fn scalar(model: &SemanticModel, annotation: &Expr) -> Option<Scalar> {
    if analysis::builtin(model, annotation, "float") {
        Some(Scalar::Float)
    } else if analysis::builtin(model, annotation, "bool") {
        Some(Scalar::Bool)
    } else if analysis::builtin(model, annotation, "int") {
        Some(Scalar::Int)
    } else if analysis::builtin(model, annotation, "str") {
        Some(Scalar::Str)
    } else {
        None
    }
}

/// The member `X` of `X | None`, `None | X`, `Optional[X]` or `Union[X, None]`.
/// ty resolves the `typing` names, so aliases and
/// quoted annotations have no member here.
fn optional_member<'a>(model: &SemanticModel, annotation: &'a Expr) -> Option<&'a Expr> {
    match annotation {
        Expr::BinOp(binary) if binary.op == Operator::BitOr => {
            with_none(&binary.left, &binary.right)
        }
        Expr::Subscript(subscript) => match special_form(model, &subscript.value)? {
            SpecialFormType::Optional => Some(&subscript.slice),
            SpecialFormType::Union => match subscript.slice.as_ref() {
                Expr::Tuple(tuple) => match tuple.elts.as_slice() {
                    [left, right] => with_none(left, right),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

fn with_none<'a>(left: &'a Expr, right: &'a Expr) -> Option<&'a Expr> {
    match (left, right) {
        (member, Expr::NoneLiteral(_)) | (Expr::NoneLiteral(_), member) => Some(member),
        _ => None,
    }
}

fn special_form(model: &SemanticModel, expr: &Expr) -> Option<SpecialFormType> {
    match InferredType::inferred_type(expr, model)? {
        InferredKind::SpecialForm(form) => Some(form),
        _ => None,
    }
}
