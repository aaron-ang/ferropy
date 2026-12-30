mod runtime;

use std::collections::HashSet;

use ruff_db::system::SystemPathBuf;
use ruff_python_ast::{Expr, Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_core::{definition::DefinitionKind, static_dunder_all};
use ty_python_semantic::{SemanticModel, types::Type};

use crate::analysis::{self, aliases::InferredType, decorators};
use crate::db::TranspilerDb;
use crate::program::{self, Program};

pub(crate) const SOURCE: &str = include_str!("../python/ferropy/__init__.py");

/// The construct that every library build rejects for `Selection::Computed`.
pub(crate) const COMPUTED_DUNDER_ALL: &str = "an `__all__` other than one literal list or tuple of strings that the module uses nowhere else, in a module without export markers";

/// Which top-level functions and classes of the entry module a library
/// exports.
pub(crate) enum Selection {
    /// Those the export marker decorates, by where their names start.
    Marked(HashSet<TextSize>),
    /// Those named in the entry's `__all__`, one literal list or tuple of
    /// strings.
    Listed(HashSet<String>),
    /// None, because the entry binds `__all__` other than to one literal list
    /// or tuple of strings, or uses the name elsewhere, first at this range. Every library build rejects
    /// it.
    Computed(TextRange),
    /// Those whose names do not start with an underscore.
    Public,
}

/// Select the exports of `program`'s entry module: the marked functions and
/// classes if any, else the names in its `__all__` if it binds one, else
/// its names without a leading underscore.
pub(crate) fn selection(program: &Program) -> Selection {
    let entry = &program.modules[0];
    let marked: HashSet<TextSize> = entry
        .parsed
        .suite()
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::FunctionDef(def) => marked(program, 0, def).then(|| def.name.range().start()),
            Stmt::ClassDef(class) => {
                marked_class(program, 0, class).then(|| class.name.range().start())
            }
            _ => None,
        })
        .collect();
    if !marked.is_empty() {
        return Selection::Marked(marked);
    }
    let db = entry.model.db();
    if let Some(names) = static_dunder_all::static_dunder_all(db, entry.model.program_file()) {
        return Selection::Listed(names.iter().map(ToString::to_string).collect());
    }
    analysis::global_definitions(&entry.model, "__all__")
        .into_iter()
        .map(|definition| definition.kind(db).target_range(&entry.parsed))
        .min_by_key(Ranged::start)
        .map_or(Selection::Public, Selection::Computed)
}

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
/// The entry's `__all__`, or else the underscore rule, applies to the name
/// the entry binds. Sorted.
pub(crate) fn public_imports(program: &Program) -> Vec<String> {
    if matches!(program.exports, Selection::Marked(_)) {
        return Vec::new();
    }
    let model = &program.modules[0].model;
    let db = model.db();
    let scope = ty_python_core::global_scope(db, model.program_file());
    let mut names: Vec<String> = ty_python_core::place_table(db, scope)
        .symbols()
        .map(|symbol| symbol.name().to_string())
        .filter(|name| unmarked_selects(program, name))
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
    match &program.exports {
        Selection::Marked(starts) => starts.contains(&start),
        _ => unmarked_selects(program, name),
    }
}

fn unmarked_selects(program: &Program, name: &str) -> bool {
    match &program.exports {
        Selection::Marked(_) | Selection::Computed(_) => false,
        Selection::Listed(names) => names.contains(name),
        Selection::Public => !name.starts_with('_'),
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
