//! Recognize the built-in exceptions that `raise` statements construct and
//! `except` clauses catch.

use std::slice;

use ruff_python_ast::{Expr, ExprCall, ExprName, StmtRaise};
use ruff_python_stdlib::builtins;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type},
};

use crate::{analysis, rust_type, syntax::Unsupported};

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
        // The runtime raises these, but their constructors take five arguments.
        let detailed = matches!(class, "UnicodeDecodeError" | "UnicodeEncodeError");
        if let Some(planned) = missing(class).or(detailed.then_some(true)) {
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

// Report whether support is planned for a class that `rt::ExceptionKind`
// lacks, or return `None` for one it has.
fn missing(class: &str) -> Option<bool> {
    match class {
        // Generators and iterators give it a meaning of its own.
        "StopIteration"
        // They have attributes that their constructors require.
        | "BaseExceptionGroup" | "ExceptionGroup" | "UnicodeTranslateError" => Some(true),
        // CPython raises it for a signal, which ends a native program.
        "KeyboardInterrupt" => Some(false),
        _ => None,
    }
}

/// For each class that an `except` clause names, its name in
/// `rt::ExceptionKind`, or the expression the emitter does not translate.
pub(crate) fn caught<'e>(
    model: &SemanticModel,
    classes: &'e Expr,
) -> impl Iterator<Item = Result<&'e str, (&'e Expr, Unsupported)>> {
    let names = match classes {
        Expr::Tuple(tuple) => &tuple.elts[..],
        class => slice::from_ref(class),
    };
    names.iter().map(|name| {
        let class = builtin_exception(model, name).ok_or_else(|| {
            let construct =
                "matching an exception with a value other than a built-in exception class";
            (name, Unsupported::new(construct, true))
        })?;
        match missing(class) {
            Some(planned) => {
                let construct = format!("matching an exception with `{class}`");
                Err((name, Unsupported::new(construct, planned)))
            }
            None => Ok(class),
        }
    })
}

/// Report whether every value of `ty` is an exception.
pub(crate) fn is_exception<'db>(model: &SemanticModel<'db>, ty: Type<'db>) -> bool {
    let (db, environment) = (model.db(), model.program_environment());
    let exceptions = KnownClass::BaseException.to_instance(db, &environment);
    !matches!(ty, Type::Never)
        && !rust_type::contains_dynamic(db, ty)
        && ty.is_assignable_to(db, &environment, exceptions)
}

/// Report whether `name` reads the exception that an `except` clause binds.
pub(crate) fn names_caught(model: &SemanticModel, name: &ExprName) -> bool {
    let db: &dyn ty_python_core::Db = model.db();
    model.reaching_definitions(name).is_some_and(|reaching| {
        let definitions = reaching.definitions();
        !definitions.is_empty()
            && definitions
                .iter()
                .all(|definition| matches!(definition.kind(db), DefinitionKind::ExceptHandler(_)))
    })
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
