//! Semantic queries for import resolution, submodule import checks, and
//! imported function bindings.

use ruff_python_ast::{Alias, ExprName, Identifier, StmtClassDef, StmtFunctionDef, StmtImportFrom};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::types::Type;

use super::Context;
use crate::analysis::{
    self,
    aliases::{self, InferredType},
    exceptions,
};
use crate::program::{self, Binding};

/// A strict-gate rejection discovered while resolving import semantics.
pub(crate) struct ImportRejection {
    pub(crate) range: TextRange,
    pub(crate) construct: String,
}

/// Resolution plan for a single alias in a `from ... import ...` statement.
pub(crate) struct ImportFromAliasPlan {
    pub(crate) marker: bool,
    pub(crate) type_name: bool,
    pub(crate) needs_check: bool,
}

/// Resolve an alias in `import` from `source`, checking block-bound and
/// cyclic re-export restrictions. `stores_value` reports whether the current
/// module's top-level state already holds a runtime value under the bound name,
/// and `block_function` reports whether `source` binds the alias via a `def`
/// inside a block.
pub(crate) fn plan_import_from_alias(
    ctx: &Context<'_, '_>,
    import: &StmtImportFrom,
    source: Option<usize>,
    alias: &Alias,
    stores_value: bool,
    block_function: bool,
) -> Result<ImportFromAliasPlan, ImportRejection> {
    let name = alias.asname.as_ref().unwrap_or(&alias.name);
    let ty = alias.inferred_type(ctx.model);
    let binding = source.map(|source| ctx.program.binding(source, &alias.name));
    // A variable can hold a function too.
    let function = source.map_or_else(
        || matches!(ty, Some(Type::FunctionLiteral(_))),
        |source| ctx.program.names_function(source, &alias.name),
    );
    // A module holds an exception class of `asyncio` as a value.
    let library = matches!(binding, Some(Binding::External))
        && ty.is_some_and(|ty| exceptions::nearest(ctx.model, ty).is_some());
    let class = !library && matches!(ty, Some(Type::ClassLiteral(_)));
    // Calls reach a function by path, so the function a module binds
    // must not depend on the path the module took.
    if (function || class)
        && let Some(Binding::Block(module)) = binding
    {
        let module = &ctx.program.modules[module].name;
        return Err(ImportRejection {
            range: alias.range(),
            construct: format!(
                "importing `{}`, which `{module}` binds in a block",
                alias.name
            ),
        });
    }
    let type_name = ty.is_some_and(|ty| aliases::is_type_object(ctx.model, ty))
        || source.is_some_and(|source| ctx.program.names_alias(source, &alias.name));
    if type_name && stores_value {
        return Err(ImportRejection {
            range: alias.range(),
            construct: format!("importing the type variable or alias `{name}` over a value"),
        });
    }
    // Importing a submodule needs no name that the package binds.
    // Another module needs a check unless the source always binds it.
    let package = ctx
        .model
        .resolve_module(import.module.as_deref(), import.level);
    let reexport = matches!(ty, Some(Type::ModuleLiteral(_)))
        && package.is_some_and(|package| program::submodule(ctx.model, package, alias).is_none())
        && (source.is_some_and(|source| ctx.program.modules[source].cyclic)
            || !matches!(binding, Some(Binding::Module | Binding::External)));
    if reexport && let Some(source) = source {
        check_reexport(ctx, source, alias.name.as_str(), alias.range())?;
    }
    let marker = type_name || function || class || matches!(ty, Some(Type::ModuleLiteral(_)));
    let source_lazy = source.is_some_and(|source| {
        ctx.program.modules[source]
            .lazy_names
            .contains(alias.name.as_str())
    });
    let needs_check = source.is_some_and(|source| {
        type_name
            || reexport
            || source_lazy
            || (ctx.program.modules[source].cyclic || block_function) && (function || class)
    });
    Ok(ImportFromAliasPlan {
        marker,
        type_name,
        needs_check,
    })
}

/// Reject a read at `range` of a module that `module` binds as `name` more
/// than once in an import cycle, where the read can run between them. Uses
/// of a module resolve to the last one.
pub(crate) fn check_reexport(
    ctx: &Context<'_, '_>,
    module: usize,
    name: &str,
    range: TextRange,
) -> Result<(), ImportRejection> {
    let module = &ctx.program.modules[module];
    if module.cyclic && analysis::global_definitions(&module.model, name).len() > 1 {
        let module = &module.name;
        return Err(ImportRejection {
            range,
            construct: format!(
                "reading the module `{name}`, which `{module}` binds more than once"
            ),
        });
    }
    Ok(())
}

/// Report whether `name`, in a class body, reads what the body binds.
pub(crate) fn reads_member(ctx: &Context<'_, '_>, name: &ExprName) -> bool {
    let db: &dyn ty_python_core::Db = ctx.model.db();
    let scope = ctx.model.scope(name.into());
    ctx.model
        .reaching_definitions(name)
        .is_some_and(|reaching| {
            let mut definitions = reaching.definitions().iter();
            definitions.any(|definition| Some(definition.file_scope(db)) == scope)
        })
}

/// Report whether every reaching definition of `name` is a type parameter
/// (`TypeVar`, `ParamSpec`, or `TypeVarTuple`), or no definition reaches it.
pub(crate) fn is_type_parameter(ctx: &Context<'_, '_>, name: &ExprName) -> bool {
    let db: &dyn ty_python_core::Db = ctx.model.db();
    ctx.model.reaching_definitions(name).is_none_or(|reaching| {
        let mut definitions = reaching.definitions().iter();
        definitions.all(|definition| {
            matches!(
                definition.kind(db),
                DefinitionKind::TypeVar(_)
                    | DefinitionKind::ParamSpec(_)
                    | DefinitionKind::TypeVarTuple(_)
            )
        })
    })
}

/// Report whether every reaching definition of `base` imports `dotted` (or a
/// submodule beneath it) without an `as` alias.
pub(crate) fn submodule_imported_on_all_paths(
    ctx: &Context<'_, '_>,
    base: &ExprName,
    dotted: &str,
) -> bool {
    let covers = |name: &str| {
        name.strip_prefix(dotted)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let db: &dyn ty_python_core::Db = ctx.model.db();
    let parsed = &ctx.program.modules[ctx.module].parsed;
    ctx.model
        .reaching_definitions(base)
        .is_some_and(|reaching| {
            let definitions = reaching.definitions();
            !definitions.is_empty()
                && definitions
                    .iter()
                    .all(|definition| match definition.kind(db) {
                        DefinitionKind::Import(kind) => {
                            let alias = kind.alias(parsed);
                            alias.asname.is_none() && covers(&alias.name)
                        }
                        _ => false,
                    })
        })
}

/// Resolve an imported function or class name when every reaching definition
/// is an import, returning its defining `(module, name)`.
pub(crate) fn resolve_imported_function(
    ctx: &Context<'_, '_>,
    call_range: TextRange,
    name: &ExprName,
    verb: &str,
) -> Result<Option<(usize, String)>, ImportRejection> {
    let db: &dyn ty_python_core::Db = ctx.model.db();
    let Some(reaching) = ctx.model.reaching_definitions(name) else {
        return Ok(None);
    };
    let definitions = reaching.definitions();
    if definitions.is_empty()
        || !definitions
            .iter()
            .all(|definition| definition.kind(db).is_import())
    {
        return Ok(None);
    }
    let parsed = &ctx.program.modules[ctx.module].parsed;
    let mut found = None;
    for definition in definitions {
        let binding = match definition.kind(db) {
            DefinitionKind::ImportFrom(kind) => {
                match ctx.program.source_index(ctx.module, kind.import(parsed)) {
                    Some(source) => ctx
                        .program
                        .binding(source, kind.alias(parsed).name.as_str()),
                    None => Binding::External,
                }
            }
            _ => Binding::Other,
        };
        let construct = match binding {
            Binding::Function(module, StmtFunctionDef { name: defined, .. })
            | Binding::Class(module, StmtClassDef { name: defined, .. })
                if found.is_none_or(|(other, name): (usize, &Identifier)| {
                    other == module && name.range() == defined.range()
                }) =>
            {
                found = Some((module, defined));
                continue;
            }
            Binding::Function(..) | Binding::Class(..) | Binding::Library(_) => format!(
                "{verb} `{}`, which imports bind to different definitions",
                name.id
            ),
            Binding::Block(module) => format!(
                "{verb} `{}`, which `{}` binds in a block",
                name.id, ctx.program.modules[module].name
            ),
            Binding::External => {
                format!("{verb} `{}`, which this module does not define", name.id)
            }
            Binding::Module | Binding::Other => {
                format!("{verb} `{}`, which is not a function", name.id)
            }
        };
        return Err(ImportRejection {
            range: call_range,
            construct,
        });
    }
    Ok(found.map(|(module, defined)| (module, defined.to_string())))
}
