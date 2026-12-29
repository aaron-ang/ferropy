//! The decorators of a `def` that run when the `def` runs.

use ruff_python_ast::{Decorator, Expr, Stmt, StmtClassDef, StmtFunctionDef};
use ty_python_semantic::{SemanticModel, types::Type};

use crate::analysis::{self, aliases::InferredType};
use crate::exports;
use crate::program::Program;

/// The `typing` functions that return the function or class they decorate
/// unchanged. Their only effect is a marker attribute, which no program reads.
const MARKERS: &[&str] = &["final", "override"];

/// The decorators of `def` that run when it is defined, in source order.
pub(crate) fn running<'a>(model: &SemanticModel, def: &'a StmtFunctionDef) -> Vec<&'a Decorator> {
    def.decorator_list
        .iter()
        .filter(|decorator| !analysis::typing_function(model, &decorator.expression, MARKERS))
        .collect()
}

/// Report whether a top-level `def` of the module at `module` runs a decorator
/// that changes the function it defines. A lone `@ferropy.export` marks the
/// function instead, which keeps its own path.
pub(crate) fn decorated(program: &Program, module: usize, def: &StmtFunctionDef) -> bool {
    !exports::marked(program, module, def)
        && !running(&program.modules[module].model, def).is_empty()
}

/// The first decorator of a method that makes it a static or class method or an
/// accessor of a property.
pub(crate) fn descriptor<'a>(
    model: &SemanticModel,
    def: &'a StmtFunctionDef,
) -> Option<&'a Decorator> {
    running(model, def).into_iter().find(|decorator| {
        ["staticmethod", "classmethod", "property"]
            .iter()
            .any(|name| analysis::builtin(model, &decorator.expression, name))
            || matches!(&decorator.expression, Expr::Attribute(attribute) if matches!(
                attribute.value.inferred_type(model),
                Some(Type::PropertyInstance(_))
            ))
    })
}

/// Report whether `def` is an `@overload` signature. The implementation that
/// follows it replaces it, and its body never runs.
pub(crate) fn overload(model: &SemanticModel, def: &StmtFunctionDef) -> bool {
    def.decorator_list
        .iter()
        .any(|decorator| is_overload(model, decorator))
}

/// Report whether the body of `class` defines an overload of the method `name`.
pub(crate) fn overloaded_method(model: &SemanticModel, class: &StmtClassDef, name: &str) -> bool {
    class.body.iter().any(|stmt| {
        matches!(stmt, Stmt::FunctionDef(def) if def.name.as_str() == name && overload(model, def))
    })
}

/// Report whether `decorator` is `typing.overload`.
pub(crate) fn is_overload(model: &SemanticModel, decorator: &Decorator) -> bool {
    analysis::typing_function(model, &decorator.expression, &["overload"])
}

/// Report whether `decorator` is one of the `typing` functions that Ferropy
/// does not call.
pub(crate) fn marks(model: &SemanticModel, decorator: &Decorator) -> bool {
    is_overload(model, decorator)
        || analysis::typing_function(model, &decorator.expression, MARKERS)
}

/// Report whether the module at `module` declares an `@overload` signature
/// for its top-level function `name`.
pub(crate) fn overloaded(program: &Program, module: usize, name: &str) -> bool {
    let module = &program.modules[module];
    module.parsed.suite().iter().any(|stmt| {
        matches!(stmt, Stmt::FunctionDef(def) if def.name.as_str() == name && overload(&module.model, def))
    })
}
