use ruff_python_ast::{Expr, Operator, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::SemanticModel;
use ty_python_semantic::types::{SpecialFormType, Type as InferredKind};

use crate::analysis::aliases::InferredType;
use crate::codegen::defaults::takes_given;
use crate::diagnostics::Report;
use crate::program::Program;
use crate::{analysis, exports, syntax};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scalar {
    Float,
    Bool,
    Int,
    Str,
}

/// A builtin annotation, or one of them with `None`.
#[derive(Clone, Copy)]
pub(super) struct Type {
    pub(super) scalar: Scalar,
    pub(super) optional: bool,
}

pub(super) struct Function<'a> {
    pub(super) definition: &'a StmtFunctionDef,
    pub(super) symbol: String,
    /// The position among the exports, which names the functions that read its defaults.
    pub(super) position: usize,
    pub(super) parameters: Vec<Type>,
    /// Whether each parameter has a flag that says if the caller gives it.
    pub(super) given: Vec<bool>,
    pub(super) returns: Type,
}

pub(super) fn check<'a>(program: &'a Program, report: &mut Report) -> Vec<Function<'a>> {
    let module = &program.modules[0];
    if !module.parsed.has_valid_syntax() {
        return Vec::new();
    }
    let reject = |report: &mut Report, range, construct: String| {
        report.add(
            module.model.file(),
            range,
            "unsupported-syntax",
            syntax::Unsupported::new(construct, false).message(),
        );
    };
    if !portable_name(&module.name) || module.name.ends_with('_') {
        reject(
            report,
            TextRange::empty(TextSize::ZERO),
            "a C ABI module name that is not a portable C identifier".into(),
        );
    }
    let mut functions = Vec::new();
    let mut selected = false;
    let mut strings = false;
    for (position, definition) in exports::functions(program).enumerate() {
        selected = true;
        if !portable_name(&definition.name) {
            reject(
                report,
                definition.name.range(),
                "a C ABI export name that is not a portable C identifier".into(),
            );
        }
        if definition.parameters.vararg.is_some() || definition.parameters.kwarg.is_some() {
            reject(
                report,
                definition.name.range(),
                "a C ABI export with a `*args` or `**kwargs` parameter".into(),
            );
        }
        let mut scalar = |annotation: &Expr| {
            let result = ty(&module.model, annotation);
            if result.is_none() {
                reject(
                    report,
                    annotation.range(),
                    "a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None`"
                        .into(),
                );
            }
            result
        };
        let parameters: Vec<_> = definition
            .parameters
            .iter_non_variadic_params()
            .map(|parameter| parameter.annotation().and_then(&mut scalar))
            .collect();
        let parameters: Option<Vec<_>> = parameters.into_iter().collect();
        let returns = definition.returns.as_deref().and_then(&mut scalar);
        strings |= returns.is_some_and(|ty: Type| ty.scalar == Scalar::Str);
        if let (Some(parameters), Some(returns)) = (parameters, returns) {
            let given = definition
                .parameters
                .iter_non_variadic_params()
                .zip(&parameters)
                .map(|(parameter, ty)| takes_given(parameter.default.as_deref(), ty.optional))
                .collect();
            functions.push(Function {
                definition,
                symbol: format!("ferropy_{}_{}", module.name, definition.name),
                position,
                parameters,
                given,
                returns,
            });
        }
    }
    if !selected {
        reject(
            report,
            TextRange::empty(TextSize::ZERO),
            "a C ABI module without exported functions".into(),
        );
    }
    if strings {
        for definition in exports::functions(program) {
            if definition.name.as_str() == "take_string" {
                reject(
                    report,
                    definition.name.range(),
                    "a C ABI export named `take_string` in a module that exports a `str` result"
                        .into(),
                );
            }
        }
    }
    functions
}

fn ty(model: &SemanticModel, annotation: &Expr) -> Option<Type> {
    if let Some(scalar) = scalar(model, annotation) {
        return Some(Type {
            scalar,
            optional: false,
        });
    }
    let scalar = scalar(model, optional_member(model, annotation)?)?;
    Some(Type {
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

fn portable_name(name: &str) -> bool {
    // C++ reserves every identifier containing a double underscore.
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.contains("__")
}
