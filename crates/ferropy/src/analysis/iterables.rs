//! The iterables that have no representation of their own, so that their syntax
//! decides how they iterate.

use ruff_python_ast::{Expr, ExprCall, ExprGenerator};
use ty_python_semantic::SemanticModel;

/// How an expression gives an iterable.
#[derive(Clone, Copy)]
pub(crate) enum Form<'e> {
    /// A call of `range`.
    Range(&'e ExprCall),
    /// A view of a dict, and the method that makes it.
    View(&'e Expr, &'e str),
    /// The class of an enumeration, which gives its members.
    Members(&'e Expr),
    /// A generator expression.
    Generator(&'e ExprGenerator),
    /// Any other expression, whose type decides.
    Value,
}

/// The form of `expr`, where `is_dict` reports whether an expression is a dict, and
/// `is_enum` whether one is the class of an enumeration.
pub(crate) fn form<'e>(
    model: &SemanticModel,
    expr: &'e Expr,
    is_dict: impl FnOnce(&Expr) -> bool,
    is_enum: impl FnOnce(&Expr) -> bool,
) -> Form<'e> {
    match expr {
        Expr::Generator(generator) => Form::Generator(generator),
        Expr::Call(call)
            if super::builtin(model, &call.func, "range") && is_fast_range(call) =>
        {
            Form::Range(call)
        }
        Expr::Call(call)
            if let Expr::Attribute(attr) = call.func.as_ref()
                && matches!(attr.attr.as_str(), "keys" | "values" | "items")
                && call.arguments.is_empty()
                && is_dict(&attr.value) =>
        {
            Form::View(&attr.value, &attr.attr)
        }
        _ if is_enum(expr) => Form::Members(expr),
        _ => Form::Value,
    }
}

fn is_fast_range(call: &ExprCall) -> bool {
    if !call.arguments.keywords.is_empty() {
        return false;
    }
    let args = call.arguments.args.as_ref();
    if args.iter().any(Expr::is_starred_expr) {
        return false;
    }
    match args {
        [_] | [_, _] => true,
        [_, _, step] => {
            let (literal, negative) = match step {
                Expr::UnaryOp(u)
                    if matches!(
                        u.op,
                        ruff_python_ast::UnaryOp::USub | ruff_python_ast::UnaryOp::UAdd
                    ) =>
                {
                    (u.operand.as_ref(), u.op == ruff_python_ast::UnaryOp::USub)
                }
                _ => (step, false),
            };
            let Expr::NumberLiteral(n) = literal else {
                return false;
            };
            let ruff_python_ast::Number::Int(i) = &n.value else {
                return false;
            };
            let value = i.as_i64().map_or_else(
                || (negative && i.as_u64() == Some(i64::MIN.unsigned_abs())).then_some(i64::MIN),
                |v| Some(if negative { -v } else { v }),
            );
            matches!(value, Some(v) if v != 0)
        }
        _ => false,
    }
}
