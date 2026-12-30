//! The standard library names that the native runtime provides.
//!
//! This table is the only list of them. The strict gate accepts a name that
//! is listed, and the emitter calls the runtime item at `path`. A name that
//! is not listed is rejected where a program imports or reads it.

use ruff_python_ast::{Expr, StmtImportFrom};
use ty_module_resolver::{Module, SearchPath};
use ty_python_semantic::{SemanticModel, types::Type};

use crate::{analysis::aliases::InferredType, rust_type::RustType};

/// How the emitter converts an argument of a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Conversion {
    /// Any value, boxed.
    Value,
}

/// A function that the runtime provides.
#[derive(Debug)]
pub(crate) struct Function {
    /// The name that Python gives the function, whatever an import calls it.
    pub(crate) name: &'static str,
    /// How each positional argument converts, in order. Every argument is
    /// optional, and the runtime takes a missing one as `None`.
    pub(crate) parameters: &'static [Conversion],
    /// The Rust representation of the result.
    pub(crate) returns: RustType,
    /// The runtime function, relative to `rt`, which returns a `Result`.
    pub(crate) path: &'static str,
}

/// A name that the runtime provides.
#[derive(Debug)]
pub(crate) enum Item {
    /// A value that the runtime reads by path. `call` marks a path that is a
    /// function, called without arguments. `ty` is the representation of the
    /// value; an `int` is an `i64` in the runtime and converts to `PyInt`.
    Constant {
        ty: RustType,
        path: &'static str,
        call: bool,
    },
    /// A function.
    Function(Function),
}

// The names that each module provides, by module. `builtins` is the module
// of the builtin functions that a name refers to when no code binds it.
static MODULES: &[(&str, &[(&str, Item)])] = &[
    (
        "builtins",
        &[(
            "input",
            Item::Function(Function {
                name: "input",
                parameters: &[Conversion::Value],
                returns: RustType::String,
                path: "stdio::input",
            }),
        )],
    ),
    (
        "sys",
        &[
            (
                "argv",
                Item::Constant {
                    ty: RustType::List,
                    path: "sys::argv",
                    call: true,
                },
            ),
            (
                "maxsize",
                Item::Constant {
                    ty: RustType::Int,
                    path: "sys::MAXSIZE",
                    call: false,
                },
            ),
            (
                "exit",
                Item::Function(Function {
                    name: "exit",
                    parameters: &[Conversion::Value],
                    returns: RustType::None,
                    path: "sys::exit",
                }),
            ),
        ],
    ),
];

/// Return the item that `module` provides under `name`, if any.
pub(crate) fn item(module: &str, name: &str) -> Option<&'static Item> {
    MODULES
        .iter()
        .find(|(listed, _)| *listed == module)?
        .1
        .iter()
        .find(|(item, _)| *item == name)
        .map(|(_, found)| found)
}

/// Return the function that `module` provides under `name`, if any.
pub(crate) fn function(module: &str, name: &str) -> Option<&'static Function> {
    match item(module, name)? {
        Item::Function(function) => Some(function),
        Item::Constant { .. } => None,
    }
}

/// Return the function that `import` takes as `name` from a module of the
/// standard library.
pub(crate) fn imported(
    model: &SemanticModel,
    import: &StmtImportFrom,
    name: &str,
) -> Option<&'static Function> {
    let module = model.resolve_module(import.module.as_deref(), import.level)?;
    function(&standard(model, module)?, name)
}

/// Return the name of the listed module of the standard library that `expr`
/// evaluates to.
pub(crate) fn module_of(model: &SemanticModel, expr: &Expr) -> Option<String> {
    let Some(Type::ModuleLiteral(literal)) = expr.inferred_type(model) else {
        return None;
    };
    standard(model, literal.module(model.db()))
}

/// Return the name of `module` if it is a listed module of the standard
/// library, and not one of the program that shares the name.
pub(crate) fn standard(model: &SemanticModel, module: Module) -> Option<String> {
    let db = model.db();
    module
        .search_path(db)
        .is_some_and(SearchPath::is_standard_library)
        .then(|| module.name(db).to_string())
        .filter(|name| MODULES.iter().any(|(listed, _)| listed == name))
}
