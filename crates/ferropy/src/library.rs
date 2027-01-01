//! Standard library lookup helpers over the pure `ferropy_hir::library`
//! table.

use ruff_python_ast::{Expr, StmtImportFrom};
use ty_module_resolver::{Db, Module, ResolverFile, SearchPath};
use ty_python_semantic::types::Type;

pub(crate) use ferropy_hir::library::{
    Conversion, Function, Item, Kind, MODULES, Operation, Parameter, function, item,
};

use crate::analysis::{Model, aliases::InferredType};

/// Return the function that `import` takes as `name` from a module of the
/// standard library.
pub(crate) fn imported(
    model: &Model,
    import: &StmtImportFrom,
    name: &str,
) -> Option<&'static Function> {
    let module = model.resolve_module(import.module.as_deref(), import.level)?;
    function(&standard(model, module)?, name)
}

/// Return the name of the listed module of the standard library that `expr`
/// evaluates to.
pub(crate) fn module_of(model: &Model, expr: &Expr) -> Option<String> {
    let Some(Type::ModuleLiteral(literal)) = expr.inferred_type(model) else {
        return None;
    };
    standard(model, literal.module(model.db()))
}

/// Return the name of `module` if it is part of the standard library.
pub(crate) fn standard_module(db: &dyn Db, module: Module) -> Option<String> {
    let path = module.search_path(db);
    path.is_some_and(SearchPath::is_standard_library)
        .then(|| module.name(db).to_string())
}

/// Return the name of `module` if it is a listed module of the standard
/// library, and not one of the program that shares the name.
pub(crate) fn standard(model: &Model, module: Module) -> Option<String> {
    standard_module(model.db(), module)
        .filter(|name| MODULES.iter().any(|(listed, _)| listed == name))
}

/// Report whether `callee` is a function that a listed module of the standard
/// library other than `builtins` defines, by its type. The function may be one
/// that the runtime does not provide, so the caller decides what the call can
/// run.
pub(crate) fn standard_callee(model: &Model, callee: &Expr) -> bool {
    let Some(ty @ Type::FunctionLiteral(_)) = callee.inferred_type(model) else {
        return false;
    };
    let db = model.db();
    let environment = model.program_environment();
    let Some(definition) = ty
        .definition(db, &environment)
        .and_then(|definition| definition.definition())
    else {
        return false;
    };
    let resolver = ResolverFile::new(
        db,
        definition.file(db),
        model.program_file().resolver_environment(db),
    );
    // The builtins are left to the analyses that name them.
    ty_module_resolver::file_to_module(db, resolver)
        .is_some_and(|module| standard(model, module).is_some_and(|name| name != "builtins"))
}

#[cfg(test)]
mod tests;
