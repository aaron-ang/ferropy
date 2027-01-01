//! Recognize the statements that name a type, and read types through the
//! names that they bind.

use ruff_db::parsed;
use ruff_python_ast::{Expr, ExprName, Stmt};
use ruff_text_size::Ranged;
use ty_python_core::definition::Definition;
use ty_python_semantic::{
    Db, HasType, SemanticModel,
    types::{KnownInstanceType, SpecialFormType, Type, TypeDefinition, TypeVarKind},
};

use crate::analysis::{self, dynamic};

/// The type of a node, with an alias that names it replaced by its value, and
/// what a test proved of a value of type `Any` in place of both.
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
        HasType::inferred_type(self, model).map(|ty| dynamic::proven(model, expand(model.db(), ty)))
    }
}

/// The `type` statement, or call of `TypeAliasType`, whose alias `expr` names.
#[expect(clippy::disallowed_methods, reason = "this looks for the alias itself")]
pub(crate) fn named<'db>(model: &SemanticModel<'db>, expr: &Expr) -> Option<Definition<'db>> {
    let alias = match HasType::inferred_type(expr, model)? {
        Type::TypeAlias(alias) => Type::KnownInstance(KnownInstanceType::TypeAliasType(alias)),
        ty => ty,
    };
    match alias.definition(model.db(), &model.program_environment())? {
        TypeDefinition::TypeAlias(definition) => Some(definition),
        _ => None,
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
                is_alias(model, &assign.targets[0], value).then_some(TypeName {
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

/// Report whether assigning `value` to `target` makes it a type alias. A name
/// that code can bind to another class is a variable that holds the class.
pub(crate) fn is_alias(model: &SemanticModel, target: &Expr, value: &Expr) -> bool {
    let plain = matches!(value, Expr::Name(_) | Expr::Attribute(_));
    if !plain && !matches!(value, Expr::Subscript(_) | Expr::BinOp(_)) {
        return false;
    }
    let Some(ty) = InferredType::inferred_type(value, model) else {
        return false;
    };
    let class = plain
        && (matches!(ty, Type::ClassLiteral(_)) || analysis::names_builtin_class(model, value));
    is_alias_object(ty) && (!class || fixed(model, target))
}

// Report whether an assignment to `target` is a statement of the module's own
// code, the only one that binds its name, and that no `del` undoes.
fn fixed(model: &SemanticModel, target: &Expr) -> bool {
    let Expr::Name(name) = target else {
        return false;
    };
    let parsed = parsed::parsed_module(model.db(), model.python_file()).load(model.db());
    let suite = parsed.suite();
    let assigned = suite.iter().any(|stmt| {
        matches!(stmt, Stmt::Assign(assign)
            if matches!(assign.targets.as_slice(), [only] if only.range() == name.range()))
    });
    assigned
        && analysis::global_definitions(model, &name.id).len() == 1
        && !analysis::deletions::within(suite).contains(name.id.as_str())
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
