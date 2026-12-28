//! Recognize the statements that name a type, and read types through the
//! names that they bind.

use ruff_python_ast::{Expr, ExprName, Stmt};
use ty_python_semantic::{
    Db, HasType, SemanticModel,
    types::{KnownInstanceType, SpecialFormType, Type, TypeVarKind},
};

/// The type of a node, with an alias that names it replaced by its value.
///
/// ty keeps an alias as a type of its own, which no match on the kind of a
/// type expects. So this takes the place of [`HasType`].
pub(crate) trait InferredType {
    /// Return the inferred type of `self`, or `None` when ty has none.
    fn inferred_type<'db>(&self, model: &SemanticModel<'db>) -> Option<Type<'db>>;
}

impl<T: HasType> InferredType for T {
    #[expect(clippy::disallowed_methods, reason = "this expands the alias")]
    fn inferred_type<'db>(&self, model: &SemanticModel<'db>) -> Option<Type<'db>> {
        HasType::inferred_type(self, model).map(|ty| expand(model.db(), ty))
    }
}

/// Replace a type alias by the type that it names. The elements of a union
/// are never aliases, but the items of a container can be.
pub(crate) fn expand<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> Type<'db> {
    while let Type::TypeAlias(alias) = ty {
        ty = alias.value_type(db);
    }
    ty
}

/// A statement that binds a name to a type, which has no native value.
pub(crate) struct TypeName<'a> {
    pub(crate) name: &'a ExprName,
    /// The expression that Python evaluates to a type when the statement runs.
    pub(crate) value: Option<&'a Expr>,
}

/// The name that `stmt` binds to a type variable or a type alias, as
/// `T = TypeVar("T")`, `type X = int`, `X: TypeAlias = int` and `X = int` do.
pub(crate) fn type_name<'a>(model: &SemanticModel, stmt: &'a Stmt) -> Option<TypeName<'a>> {
    match stmt {
        Stmt::TypeAlias(alias) => Some(TypeName {
            name: alias.name.as_name_expr()?,
            value: None,
        }),
        Stmt::AnnAssign(assign) if declares_alias(model, &assign.annotation) => Some(TypeName {
            name: assign.target.as_name_expr()?,
            value: Some(assign.value.as_deref()?),
        }),
        Stmt::Assign(assign) => {
            let [Expr::Name(name)] = assign.targets.as_slice() else {
                return None;
            };
            let value = assign.value.as_ref();
            if value.is_call_expr() {
                let ty = InferredType::inferred_type(value, model)?;
                is_type_variable(model, ty).then_some(TypeName { name, value: None })
            } else {
                is_alias(model, value).then_some(TypeName {
                    name,
                    value: Some(value),
                })
            }
        }
        _ => None,
    }
}

/// Report whether `annotation` is `TypeAlias`.
pub(crate) fn declares_alias(model: &SemanticModel, annotation: &Expr) -> bool {
    matches!(
        InferredType::inferred_type(annotation, model),
        Some(Type::SpecialForm(SpecialFormType::TypeAlias))
    )
}

/// Report whether `expr` names `typing.Annotated`.
pub(crate) fn is_annotated(model: &SemanticModel, expr: &Expr) -> bool {
    matches!(
        InferredType::inferred_type(expr, model),
        Some(Type::SpecialForm(SpecialFormType::Annotated))
    )
}

/// Report whether assigning `value` to a name makes the name a type alias.
pub(crate) fn is_alias(model: &SemanticModel, value: &Expr) -> bool {
    matches!(
        value,
        Expr::Name(_) | Expr::Attribute(_) | Expr::Subscript(_) | Expr::BinOp(_)
    ) && InferredType::inferred_type(value, model).is_some_and(is_alias_object)
}

/// Report whether `ty` is that of a type variable or a type alias itself, not
/// of its values. A class can also be the value of an alias.
pub(crate) fn is_type_object(model: &SemanticModel, ty: Type) -> bool {
    is_type_variable(model, ty) || is_alias_object(ty) && !matches!(ty, Type::ClassLiteral(_))
}

/// Report whether `ty` is that of a `TypeVar` or `ParamSpec` itself.
pub(crate) fn is_type_variable(model: &SemanticModel, ty: Type) -> bool {
    matches!(ty, Type::KnownInstance(KnownInstanceType::TypeVar(variable))
    if matches!(
        variable.kind(model.db()),
        TypeVarKind::LegacyTypeVar | TypeVarKind::LegacyParamSpec
    ))
}

fn is_alias_object(ty: Type) -> bool {
    matches!(
        ty,
        Type::ClassLiteral(_)
            | Type::GenericAlias(_)
            | Type::KnownInstance(
                KnownInstanceType::TypeAliasType(_)
                    | KnownInstanceType::UnionType(_)
                    | KnownInstanceType::Literal(_)
                    | KnownInstanceType::Annotated(_)
                    | KnownInstanceType::TypeGenericAlias(_)
                    | KnownInstanceType::Callable(_)
                    | KnownInstanceType::LiteralStringAlias(_)
            )
    )
}
