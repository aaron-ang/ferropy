//! Recognize the built-in exceptions that a `raise` statement constructs.

use ruff_python_ast::{Expr, ExprCall, StmtRaise};
use ruff_python_stdlib::builtins;
use ty_python_semantic::SemanticModel;

use crate::{analysis, syntax::Unsupported};

/// The built-in exception that an expression in a `raise` statement makes.
pub(crate) struct Raised<'e> {
    /// Its class, which `rt::ExceptionKind` names the same way.
    pub(crate) class: &'e str,
    pub(crate) argument: Option<&'e Expr>,
}

impl<'e> Raised<'e> {
    /// Resolve a class such as `ValueError` or a call such as
    /// `ValueError("text")`, or name what the emitter does not translate.
    pub(crate) fn of(model: &SemanticModel, expr: &'e Expr) -> Result<Self, Unsupported> {
        let (class, arguments) = match expr {
            Expr::Call(ExprCall {
                func, arguments, ..
            }) => (func.as_ref(), Some(arguments)),
            class => (class, None),
        };
        let class = builtin_exception(model, class).ok_or_else(|| {
            Unsupported::new("raising a value other than a built-in exception", true)
        })?;
        let planned = match class {
            // Generators and iterators give it a meaning of its own.
            "StopIteration"
            // They have attributes that their constructors require.
            | "BaseExceptionGroup" | "ExceptionGroup" | "UnicodeDecodeError"
            | "UnicodeEncodeError" | "UnicodeTranslateError" => Some(true),
            // CPython ends the process with a signal for it.
            "KeyboardInterrupt" => Some(false),
            _ => None,
        };
        if let Some(planned) = planned {
            return Err(Unsupported::new(format!("raising `{class}`"), planned));
        }
        let argument = match arguments.map(|arguments| arguments.args.as_ref()) {
            None | Some([]) => None,
            Some([argument]) => Some(argument),
            Some(_) => {
                return Err(Unsupported::new(
                    "raising an exception with more than one argument",
                    true,
                ));
            }
        };
        Ok(Self { class, argument })
    }
}

// The name of the built-in exception class that `expr` refers to. ty rejects
// the classes that the checked release does not have.
fn builtin_exception<'e>(model: &SemanticModel, expr: &'e Expr) -> Option<&'e str> {
    let Expr::Name(name) = expr else {
        return None;
    };
    let class = match name.id.as_str() {
        "EnvironmentError" | "IOError" | "WindowsError" => "OSError",
        class if builtins::is_exception(class, u8::MAX) => class,
        _ => return None,
    };
    analysis::builtin(model, expr, &name.id).then_some(class)
}

/// The exception that a `raise` statement names as the cause, unless it is
/// `None`.
pub(crate) fn cause(raise: &StmtRaise) -> Option<&Expr> {
    raise
        .cause
        .as_deref()
        .filter(|cause| !cause.is_none_literal_expr())
}
