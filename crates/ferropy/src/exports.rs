mod runtime;

use std::collections::HashSet;

use ruff_db::system::SystemPathBuf;
use ruff_python_ast::{Expr, Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{SemanticModel, types::Type};

use crate::analysis::{self, aliases::InferredType, decorators};
use crate::db::TranspilerDb;
use crate::program::{self, Program};

pub(crate) const SOURCE: &str = include_str!("../python/ferropy/__init__.py");

#[derive(Default)]
pub(crate) struct Embedded {
    pub(crate) roots: Vec<SystemPathBuf>,
    pub(crate) files: Vec<(&'static str, &'static str)>,
}

pub(crate) fn embedded(db: &TranspilerDb, programs: &[Program]) -> Embedded {
    if programs.iter().any(imported) {
        Embedded {
            roots: vec![db.embedded_root()],
            files: vec![("ferropy/__init__.py", SOURCE)],
        }
    } else {
        Embedded::default()
    }
}

pub(crate) fn marker(program: &Program, model: &SemanticModel, expr: &Expr) -> bool {
    let db = model.db();
    expr.inferred_type(model)
        .and_then(|ty| ty.definition(db, &model.program_environment()))
        .and_then(|definition| definition.definition())
        .is_some_and(|definition| {
            definition.file(db) == program.export_stub
                && definition.name(db).as_deref() == Some("export")
        })
}

pub(crate) fn module(program: &Program, model: &SemanticModel, expr: &Expr) -> bool {
    matches!(
        expr.inferred_type(model),
        Some(Type::ModuleLiteral(literal))
            if literal.module(model.db()).file(model.db()) == Some(program.export_stub)
    )
}

pub(crate) fn marked(program: &Program, module: usize, def: &StmtFunctionDef) -> bool {
    def.decorator_list.len() == 1
        && marker(
            program,
            &program.modules[module].model,
            &def.decorator_list[0].expression,
        )
        && runtime::available(program, module, &def.decorator_list[0].expression)
}

/// Whether a class is marked by any of its decorators, which may stack with
/// others such as `@dataclass`.
pub(crate) fn marked_class(program: &Program, module: usize, class: &StmtClassDef) -> bool {
    class.decorator_list.iter().any(|decorator| {
        marker(
            program,
            &program.modules[module].model,
            &decorator.expression,
        ) && runtime::available(program, module, &decorator.expression)
    })
}

pub(crate) fn functions<'a>(program: &'a Program) -> impl Iterator<Item = &'a StmtFunctionDef> {
    let module = &program.modules[0];
    module.parsed.suite().iter().filter_map(move |stmt| {
        let Stmt::FunctionDef(def) = stmt else {
            return None;
        };
        (selected(program, def) && !analysis::unreachable(&module.model, stmt.range()))
            .then_some(def)
    })
}

/// The names that an unmarked entry makes public because they bind a function
/// or class of a bundled module, by an import, with or without `as` or `*`.
/// The underscore rule applies to the name the entry binds. Sorted.
pub(crate) fn public_imports(program: &Program) -> Vec<String> {
    if !program.explicit_exports.is_empty() {
        return Vec::new();
    }
    let model = &program.modules[0].model;
    let db = model.db();
    let scope = ty_python_core::global_scope(db, model.program_file());
    let mut names: Vec<String> = ty_python_core::place_table(db, scope)
        .symbols()
        .map(|symbol| symbol.name().to_string())
        .filter(|name| !name.starts_with('_'))
        .filter(|name| reaches_item(program, 0, name, &mut HashSet::new()))
        .collect();
    names.sort();
    names
}

// Report whether `name`, in `module`, can bind a function or class of a bundled
// module. The entry's own functions and classes do not count: `selected` picks
// them. The imports in `seen` are followed once, which stops a cycle.
fn reaches_item(
    program: &Program,
    module: usize,
    name: &str,
    seen: &mut HashSet<(usize, String)>,
) -> bool {
    if !seen.insert((module, name.to_string())) {
        return false;
    }
    let Some(resolution) = program.module_definitions(module, name) else {
        return false;
    };
    let db = program.modules[0].model.db();
    resolution.definitions().iter().any(|&definition| {
        let Some(owner) = program.module_index(definition.file(db)) else {
            return false;
        };
        let parsed = &program.modules[owner].parsed;
        match definition.kind(db) {
            DefinitionKind::Function(_) | DefinitionKind::Class(_) => owner != 0,
            DefinitionKind::ImportFrom(import) => program
                .source_index(owner, import.import(parsed))
                .is_some_and(|source| {
                    reaches_item(program, source, &import.alias(parsed).name, seen)
                }),
            DefinitionKind::StarImport(import) => program
                .source_index(owner, import.import(parsed))
                .is_some_and(|source| reaches_item(program, source, name, seen)),
            _ => false,
        }
    })
}

/// Report whether a library build exports `def`, a top-level function of the
/// first module. The implementation of an overloaded function stands for its
/// signatures.
pub(crate) fn selected(program: &Program, def: &StmtFunctionDef) -> bool {
    if decorators::overload(&program.modules[0].model, def) {
        false
    } else {
        selected_name(program, def.name.as_str(), def.name.range().start())
    }
}

pub(crate) fn selected_class(program: &Program, class: &StmtClassDef) -> bool {
    selected_name(program, class.name.as_str(), class.name.range().start())
}

fn selected_name(program: &Program, name: &str, start: TextSize) -> bool {
    if program.explicit_exports.is_empty() {
        !name.starts_with('_')
    } else {
        program.explicit_exports.contains(&start)
    }
}

fn imported(program: &Program) -> bool {
    program.modules.iter().any(|module| {
        program::runtime_imports(module.parsed.suite(), &module.dead)
            .into_iter()
            .any(|(stmt, _)| {
                let resolves = |name: Option<&str>, level| {
                    module
                        .model
                        .resolve_module(name, level)
                        .is_some_and(|resolved| {
                            resolved.file(module.model.db()) == Some(program.export_stub)
                        })
                };
                match stmt {
                    Stmt::Import(import) => import
                        .names
                        .iter()
                        .any(|alias| resolves(Some(&alias.name), 0)),
                    Stmt::ImportFrom(import) => resolves(import.module.as_deref(), import.level),
                    _ => false,
                }
            })
    })
}

#[cfg(test)]
mod tests;
