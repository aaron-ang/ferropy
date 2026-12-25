use std::{collections::HashSet, ptr, slice};

use ruff_python_ast::{Stmt, StmtFunctionDef};
use ruff_text_size::Ranged as _;
use ty_python_semantic::SemanticModel;

use super::{Program, Reach, bound_name, import_statements};
use crate::analysis;

/// What a module's namespace binds a name to once the module has run.
pub(crate) enum Binding<'a> {
    /// A function the program defines, with the module that defines it. A
    /// def in a block binds it only on the paths that run the def.
    Function(usize, &'a StmtFunctionDef),
    /// A module that binds the name by an import in a block, or by a def in
    /// a block and another statement, so its value depends on the path the
    /// module took.
    Block(usize),
    /// A name imported from outside the program, such as `typing.cast`.
    External,
    /// No function: another value, or nothing.
    Other,
}

impl Program<'_> {
    /// Return what `name` names in `module`'s namespace once the module has
    /// run, following top-level `from ... import` re-exports.
    pub(crate) fn binding(&self, module: usize, name: &str) -> Binding<'_> {
        let mut seen = HashSet::new();
        let (mut module, mut name) = (module, name);
        while seen.insert((module, name)) {
            let current = &self.modules[module];
            let suite = current.parsed.suite();
            if block_binds(&current.model, suite, name) {
                return Binding::Block(module);
            }
            // The last top-level binding is the one other modules see. A
            // re-export names the module and name to follow.
            let mut last = None;
            for stmt in suite {
                match stmt {
                    Stmt::FunctionDef(def) if def.name.as_str() == name => {
                        last = Some(Ok(Binding::Function(module, def)));
                    }
                    Stmt::Import(import)
                        if import
                            .names
                            .iter()
                            .any(|alias| bound_name(alias, false) == name) =>
                    {
                        last = Some(Ok(Binding::Other));
                    }
                    Stmt::ImportFrom(import) => {
                        let Some(alias) = import
                            .names
                            .iter()
                            .find(|alias| bound_name(alias, true) == name)
                        else {
                            continue;
                        };
                        let source = current
                            .model
                            .resolve_module(import.module.as_deref(), import.level)
                            .and_then(|m| m.file(current.model.db()))
                            .and_then(|file| self.index.get(&file));
                        last = Some(match source {
                            Some(&source) => Err((source, alias.name.as_str())),
                            None => Ok(Binding::External),
                        });
                    }
                    _ => {}
                }
            }
            // A def in a block binds the function on the paths that run it.
            let block = analysis::scope_functions(&current.model, suite)
                .into_iter()
                .find(|def| {
                    def.name.as_str() == name
                        && !suite.iter().any(|stmt| {
                            stmt.as_function_def_stmt()
                                .is_some_and(|top| ptr::eq(top, *def))
                        })
                });
            let last = match (block, last) {
                (Some(def), None) => return Binding::Function(module, def),
                (Some(_), Some(_)) => return Binding::Block(module),
                (None, last) => last,
            };
            match last {
                Some(Err(next)) => (module, name) = next,
                Some(Ok(found)) => return found,
                None => return Binding::Other,
            }
        }
        Binding::Other
    }
}

// Report whether an import in a reachable module-level block binds `name`.
// A function's import binds a local, since `global` is rejected.
fn block_binds(model: &SemanticModel, suite: &[Stmt], name: &str) -> bool {
    suite
        .iter()
        .filter(|stmt| !matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_)))
        .flat_map(|stmt| import_statements(slice::from_ref(stmt), Reach::Namespace))
        .filter(|stmt| !analysis::unreachable(model, stmt.range()))
        .any(|stmt| match stmt {
            Stmt::Import(import) => import
                .names
                .iter()
                .any(|alias| bound_name(alias, false) == name),
            Stmt::ImportFrom(import) => import
                .names
                .iter()
                .any(|alias| bound_name(alias, true) == name),
            _ => false,
        })
}
