//! Recognize the statements that name a type, and read types through the
//! names that they bind.

use ruff_db::{PythonFile, files::File, parsed};
use ruff_python_ast::{
    AnyNodeRef, Expr, ExprAttribute, ExprBinOp, ExprCall, ExprName, ExprRef, ExprStringLiteral,
    ModExpression, Stmt, StmtFunctionDef,
};
use ruff_python_parser::Parsed;
use ruff_text_size::Ranged;
use ty_module_resolver::Module;
use ty_python_core::{
    ProgramFile,
    definition::Definition,
    scope::{FileScopeId, Scope},
};
use ty_python_semantic::{
    Db, DefinitionResolution, HasDefinition, HasType, ImportAliasResolution, ProgramEnvironment,
    ResolvedDefinition, SemanticModel, TypeQualifiers,
    types::{
        KnownInstanceType, SpecialFormType, Type, TypeDefinition, TypeVarKind,
        ide_support::{self, CallSignatureDetails},
    },
};

use crate::analysis::{self, dynamic};

/// A wrapper around [`SemanticModel`] whose inner model stays private to this
/// module so that callers must go through [`InferredType`] instead of calling
/// [`HasType::inferred_type`] directly.
pub(crate) struct Model<'db>(SemanticModel<'db>);

impl<'db> Model<'db> {
    pub(crate) fn new(db: &'db dyn Db, file: ProgramFile<'db>) -> Self {
        Self(SemanticModel::new(db, file))
    }

    pub(crate) fn db(&self) -> &'db dyn Db {
        self.0.db()
    }

    pub(crate) fn file(&self) -> File {
        self.0.file()
    }

    pub(crate) fn program_file(&self) -> ProgramFile<'db> {
        self.0.program_file()
    }

    pub(crate) fn python_file(&self) -> PythonFile<'db> {
        self.0.python_file()
    }

    pub(crate) fn program_environment(&self) -> ProgramEnvironment<'db> {
        self.0.program_environment()
    }

    pub(crate) fn scope(&self, node: AnyNodeRef<'_>) -> Option<FileScopeId> {
        self.0.scope(node)
    }

    pub(crate) fn ancestor_scopes(
        &self,
        node: AnyNodeRef<'_>,
    ) -> impl Iterator<Item = (FileScopeId, &Scope)> + '_ {
        self.0.ancestor_scopes(node)
    }

    pub(crate) fn reaching_definitions(
        &self,
        name: &ExprName,
    ) -> Option<DefinitionResolution<'db>> {
        self.0.reaching_definitions(name)
    }

    pub(crate) fn resolve_module(&self, module: Option<&str>, level: u32) -> Option<Module<'db>> {
        self.0.resolve_module(module, level)
    }

    pub(crate) fn definitions_for_module_global(
        &self,
        module: Module<'db>,
        name: &str,
    ) -> Option<DefinitionResolution<'db>> {
        self.0.definitions_for_module_global(module, name)
    }

    pub(crate) fn type_qualifiers(&self, expr: ExprRef<'_>) -> TypeQualifiers {
        self.0.type_qualifiers(expr)
    }

    pub(crate) fn enter_string_annotation(
        &self,
        string_expr: &ExprStringLiteral,
    ) -> Option<(Parsed<ModExpression>, Self)> {
        self.0
            .enter_string_annotation(string_expr)
            .map(|(parsed, model)| (parsed, Self(model)))
    }

    pub(crate) fn definition_of<T: HasDefinition>(&self, node: &T) -> Definition<'db> {
        node.definition(&self.0)
    }

    pub(crate) fn definitions_for_bin_op(
        &self,
        binary: &ExprBinOp,
    ) -> Option<(Vec<ResolvedDefinition<'db>>, Type<'db>)> {
        ty_python_semantic::definitions_for_bin_op(&self.0, binary)
    }

    pub(crate) fn static_member_type_for_attribute(
        &self,
        attribute: &ExprAttribute,
    ) -> Option<Type<'db>> {
        ide_support::static_member_type_for_attribute(&self.0, attribute)
    }

    pub(crate) fn definitions_for_attribute(
        &self,
        attribute: &ExprAttribute,
    ) -> Vec<ResolvedDefinition<'db>> {
        ide_support::definitions_for_attribute(&self.0, attribute)
    }

    pub(crate) fn definitions_for_name(
        &self,
        name: &str,
        node: AnyNodeRef<'_>,
        resolution: ImportAliasResolution,
    ) -> Vec<ResolvedDefinition<'db>> {
        ide_support::definitions_for_name(&self.0, name, node, resolution)
    }

    pub(crate) fn call_signature_details(&self, call: &ExprCall) -> Vec<CallSignatureDetails<'db>> {
        ide_support::call_signature_details(&self.0, call)
    }

    pub(crate) fn function_definitions_rev(
        &self,
        function: &StmtFunctionDef,
    ) -> impl Iterator<Item = Definition<'db>> + 'db {
        ide_support::function_definitions_rev(&self.0, function)
    }
}

/// The type of a node, with an alias that names it replaced by its value, and
/// what a test proved of a value of type `Any` in place of both.
///
/// ty keeps an alias as a type of its own, which no match on the kind of a
/// type expects. So this takes the place of [`HasType`].
pub(crate) trait InferredType {
    /// Return the inferred type of `self`, or `None` when ty has none.
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>>;
}

impl<T: HasType> InferredType for T {
    #[expect(clippy::disallowed_methods, reason = "this expands the alias")]
    fn inferred_type<'db>(&self, model: &Model<'db>) -> Option<Type<'db>> {
        HasType::inferred_type(self, &model.0)
            .map(|ty| dynamic::proven(model, expand(model.db(), ty)))
    }
}

/// Return the type ty infers for `expr` without expanding type aliases or
/// dynamic proofs, for dumps that show aliases by name.
#[expect(clippy::disallowed_methods, reason = "the dump shows an alias by name")]
pub(crate) fn unexpanded<'db>(model: &Model<'db>, expr: &Expr) -> Option<Type<'db>> {
    HasType::inferred_type(expr, &model.0)
}

/// The `type` statement, or call of `TypeAliasType`, whose alias `expr` names.
#[expect(clippy::disallowed_methods, reason = "this looks for the alias itself")]
pub(crate) fn named<'db>(model: &Model<'db>, expr: &Expr) -> Option<Definition<'db>> {
    let alias = match HasType::inferred_type(expr, &model.0)? {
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
pub(crate) fn type_name<'a>(model: &Model, stmt: &'a Stmt) -> Option<TypeName<'a>> {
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
pub(crate) fn declares_alias(model: &Model, annotation: &Expr) -> bool {
    matches!(
        InferredType::inferred_type(annotation, model),
        Some(Type::SpecialForm(SpecialFormType::TypeAlias))
    )
}

/// Report whether `expr` names `typing.Annotated`.
pub(crate) fn is_annotated(model: &Model, expr: &Expr) -> bool {
    matches!(
        InferredType::inferred_type(expr, model),
        Some(Type::SpecialForm(SpecialFormType::Annotated))
    )
}

/// Report whether assigning `value` to `target` makes it a type alias. A name
/// that code can bind to another class is a variable that holds the class.
pub(crate) fn is_alias(model: &Model, target: &Expr, value: &Expr) -> bool {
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
fn fixed(model: &Model, target: &Expr) -> bool {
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
pub(crate) fn is_type_object(model: &Model, ty: Type) -> bool {
    is_type_variable(model, ty) || is_alias_object(ty) && !matches!(ty, Type::ClassLiteral(_))
}

/// Report whether `ty` is that of a `TypeVar` or `ParamSpec` itself.
pub(crate) fn is_type_variable(model: &Model, ty: Type) -> bool {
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
