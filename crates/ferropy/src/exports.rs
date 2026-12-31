//! Which functions and classes a library build exports.

use std::collections::HashSet;

use ruff_python_ast::{Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{definition::DefinitionKind, static_dunder_all};

use crate::analysis::{self, decorators};
use crate::diagnostics::Report;
use crate::program::Program;
use crate::syntax::Unsupported;

// The construct that every library build rejects for `Selection::Computed`.
const COMPUTED_DUNDER_ALL: &str = "an `__all__` other than one literal list or tuple of strings that the module uses nowhere else";

/// Which top-level functions and classes of the entry module a library
/// exports.
pub(crate) enum Selection {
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

/// Add an error to `report` when the entry module of `program` computes its
/// `__all__`.
pub(crate) fn report_computed(program: &Program, report: &mut Report) {
    if let Selection::Computed(range) = program.exports {
        report.add(
            program.modules[0].model.file(),
            range,
            "unsupported-syntax",
            Unsupported::new(COMPUTED_DUNDER_ALL, false).message(),
        );
    }
}

/// Select the exports of `program`'s entry module: the names in its
/// `__all__` if it binds one, else its names without a leading underscore.
pub(crate) fn selection(program: &Program) -> Selection {
    let entry = &program.modules[0];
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

/// The names that the entry makes public because they bind a function or
/// class of a bundled module, by an import, with or without `as` or `*`.
/// The entry's `__all__`, or else the underscore rule, applies to the name
/// the entry binds. Sorted.
pub(crate) fn public_imports(program: &Program) -> Vec<String> {
    let model = &program.modules[0].model;
    let db = model.db();
    let scope = ty_python_core::global_scope(db, model.program_file());
    let mut names: Vec<String> = ty_python_core::place_table(db, scope)
        .symbols()
        .map(|symbol| symbol.name().to_string())
        .filter(|name| selected_name(program, name))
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
        selected_name(program, def.name.as_str())
    }
}

pub(crate) fn selected_class(program: &Program, class: &StmtClassDef) -> bool {
    selected_name(program, class.name.as_str())
}

fn selected_name(program: &Program, name: &str) -> bool {
    match &program.exports {
        Selection::Computed(_) => false,
        Selection::Listed(names) => names.contains(name),
        Selection::Public => !name.starts_with('_'),
    }
}

#[cfg(test)]
mod tests;
