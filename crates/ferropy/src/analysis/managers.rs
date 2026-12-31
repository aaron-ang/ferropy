//! What a `with` statement needs to know about its managers.

use ruff_db::parsed;
use ruff_python_ast::Expr;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type, list_members},
};

use super::{aliases::InferredType, dunder::Dunder};

/// Report whether a `with` statement over `manager`, or an `async with` one if
/// `is_async`, can suppress an exception. It cannot if the `__exit__` or
/// `__aexit__` of its class is annotated with a literal `None`, because the gate
/// rejects a subclass whose method returns `bool` then.
pub(crate) fn suppresses(model: &SemanticModel, manager: &Expr, is_async: bool) -> bool {
    let db = model.db();
    let environment = model.program_environment();
    let (_, method) = Dunder::managers(is_async);
    let exit = manager.inferred_type(model).and_then(|ty| {
        list_members::all_members(db, &environment, ty)
            .into_iter()
            .find(|member| member.name == <&str>::from(method))
    });
    let Some(definition) = exit
        .and_then(|exit| exit.ty.definition(db, &environment))
        .and_then(|definition| definition.definition())
    else {
        return true;
    };
    let DefinitionKind::Function(function) = definition.kind(db) else {
        return true;
    };
    let module = parsed::parsed_module(db, definition.python_file(db)).load(db);
    !matches!(
        function.node(&module).returns.as_deref(),
        Some(Expr::NoneLiteral(_))
    )
}

/// Report whether `ty` is a class of exceptions, `TracebackType` or either
/// beside `None`. A parameter of `__exit__` with such a type has no
/// representation of its own: it holds the exception or the `None` of the
/// second parameter, and the gate lets the method only test it or pass it on.
pub(crate) fn opaque_type(model: &SemanticModel, ty: Type) -> bool {
    let (db, environment) = (model.db(), model.program_environment());
    let exceptions = KnownClass::BaseException.to_subclass_of(db, &environment);
    let opaque = |ty: Type| match ty {
        Type::SubclassOf(_) => ty.is_assignable_to(db, &environment, exceptions),
        Type::NominalInstance(_) => ty
            .definition(db, &environment)
            .and_then(|definition| definition.definition())
            .is_some_and(|class| {
                class.name(db).as_deref() == Some("TracebackType")
                    && class.file(db).path(db).is_vendored_path()
            }),
        _ => false,
    };
    match ty {
        Type::Union(union) => {
            let (none, others): (Vec<_>, Vec<_>) = union
                .elements(db)
                .iter()
                .copied()
                .partition(|ty| ty.is_none(db));
            !none.is_empty() && others.into_iter().all(opaque)
        }
        ty => opaque(ty),
    }
}

/// Report whether `annotation` has a type that [`opaque_type`] accepts.
pub(crate) fn opaque_annotation(model: &SemanticModel, annotation: &Expr) -> bool {
    annotation
        .inferred_type(model)
        .is_some_and(|ty| opaque_type(model, ty))
}

/// Report whether `annotation` is `object`.
pub(crate) fn object_annotation(model: &SemanticModel, annotation: &Expr) -> bool {
    let object = KnownClass::Object.to_instance(model.db(), &model.program_environment());
    annotation.inferred_type(model) == Some(object)
}
