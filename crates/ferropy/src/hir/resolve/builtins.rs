//! Shared builtin method and literal resolution helpers used by both
//! validation and codegen.

use ruff_python_ast::{Expr, Int, Number};

use crate::analysis::{self, Model};
use crate::hir::ops::HirUnaryOp;
use crate::rust_type::RustType;

/// Report whether `callee` is a method that `bytes` itself provides.
pub(crate) fn bytes_class_method(model: &Model, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        matches!(attr.attr.as_str(), "fromhex" | "maketrans")
            && analysis::builtin(model, &attr.value, "bytes")
    })
}

/// Report whether `callee` is `str.maketrans`, which `str` itself provides.
pub(crate) fn str_class_method(model: &Model, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        attr.attr.as_str() == "maketrans"
            && analysis::builtin_class(model, &attr.value) == Some("Str")
    })
}

/// Report whether `callee` is `dict.fromkeys`, which the emitter calls on the
/// builtin class.
pub(crate) fn dict_class_method(model: &Model, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        attr.attr.as_str() == "fromkeys"
            && analysis::builtin_class(model, &attr.value) == Some("Dict")
    })
}

/// The parameters that a call can name of `bytes`, for `None`, or of a method
/// of `receiver`. ty reports the names that only take a positional argument.
pub(crate) fn method_parameters(
    receiver: Option<RustType>,
    method: &str,
) -> Option<&'static [&'static str]> {
    Some(match (receiver, method) {
        (None, "bytes") => &["source", "encoding", "errors"],
        (None, "pow") => &["base", "exp", "mod"],
        (None, "round") => &["number", "ndigits"],
        (Some(RustType::Bytes), "decode") | (Some(RustType::String), "encode") => {
            &["encoding", "errors"]
        }
        (Some(RustType::Bytes | RustType::String), "split" | "rsplit") => &["sep", "maxsplit"],
        (Some(RustType::Bytes | RustType::String), "splitlines") => &["keepends"],
        (Some(RustType::Bytes | RustType::String), "expandtabs") => &["tabsize"],
        (Some(RustType::Bytes), "hex") => &["sep", "bytes_per_sep"],
        (Some(RustType::Bytes), "translate") => &["table", "delete"],
        (Some(RustType::Bytes | RustType::String), "replace") => &["old", "new", "count"],
        (
            Some(RustType::String),
            "find" | "rfind" | "index" | "rindex" | "count" | "startswith" | "endswith"
            | "partition" | "rpartition" | "strip" | "lstrip" | "rstrip" | "join" | "removeprefix"
            | "removesuffix",
        ) => &[],
        _ => return None,
    })
}

// The AST stores the minus sign separately, so the magnitude of i64::MIN
// is the one supported positive operand that does not itself fit in i64.
pub(crate) fn signed_literal(expr: &Expr) -> Option<i64> {
    let (literal, negative) = match expr {
        Expr::UnaryOp(u) => match HirUnaryOp::from(u.op) {
            HirUnaryOp::USub => (u.operand.as_ref(), true),
            HirUnaryOp::UAdd => (u.operand.as_ref(), false),
            HirUnaryOp::Invert | HirUnaryOp::Not => (expr, false),
        },
        _ => (expr, false),
    };
    let Expr::NumberLiteral(n) = literal else {
        return None;
    };
    let Number::Int(i) = &n.value else {
        return None;
    };
    if negative && *i == Int::from(i64::MIN.unsigned_abs()) {
        return Some(i64::MIN);
    }
    i.as_i64()
        .map(|value| if negative { -value } else { value })
}
