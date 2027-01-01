//! Shared builtin method and literal resolution helpers used by both
//! validation and codegen.

use ruff_python_ast::{Expr, Int, Number, UnaryOp};

use crate::analysis::{self, Model};
use crate::hir::builtins;

/// Report whether `callee` is a method that `bytes` itself provides.
pub(crate) fn bytes_class_method(model: &Model, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        builtins::is_bytes_class_method_name(attr.attr.as_str())
            && analysis::builtin(model, &attr.value, "bytes")
    })
}

/// Report whether `callee` is `str.maketrans`, which `str` itself provides.
pub(crate) fn str_class_method(model: &Model, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        builtins::is_str_class_method_name(attr.attr.as_str())
            && analysis::builtin_class(model, &attr.value) == Some("Str")
    })
}

/// Report whether `callee` is `dict.fromkeys`, which the emitter calls on the
/// builtin class.
pub(crate) fn dict_class_method(model: &Model, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        builtins::is_dict_class_method_name(attr.attr.as_str())
            && analysis::builtin_class(model, &attr.value) == Some("Dict")
    })
}

// The AST stores the minus sign separately, so the magnitude of i64::MIN
// is the one supported positive operand that does not itself fit in i64.
pub(crate) fn signed_literal(expr: &Expr) -> Option<i64> {
    let (literal, negative) = match expr {
        Expr::UnaryOp(u) if matches!(u.op, UnaryOp::USub | UnaryOp::UAdd) => {
            (u.operand.as_ref(), u.op == UnaryOp::USub)
        }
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
