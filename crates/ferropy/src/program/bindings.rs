use std::{collections::HashSet, ptr};

use ruff_python_ast::{StmtClassDef, StmtFunctionDef};
use ty_python_core::{BindingKind, definition::DefinitionKind};
use ty_python_semantic::DefinitionResolution;

use super::Program;

/// What a module's namespace binds a name to once the module has run.
pub(crate) enum Binding<'a> {
    /// A function the program defines, with the module that defines it.
    Function(usize, &'a StmtFunctionDef),
    /// A class the program defines, with the module that defines it.
    Class(usize, &'a StmtClassDef),
    /// A module whose binding is not proven to have one defined end-of-scope value.
    Block(usize),
    /// A name imported from outside the program, such as `typing.cast`.
    External,
    /// No function or class: another value, or nothing.
    Other,
}

impl<'db> Program<'db> {
    /// Return the definitions ty resolves for a module global after initialization.
    pub(crate) fn module_definitions(
        &self,
        module: usize,
        name: &str,
    ) -> Option<DefinitionResolution<'db>> {
        let model = &self.modules[module].model;
        let db = model.db();
        let resolved =
            ty_module_resolver::file_to_module(db, model.program_file().resolver_file(db))?;
        model.definitions_for_module_global(resolved, name)
    }

    /// Return what `name` names in `module`'s namespace once the module has
    /// run, following top-level `from ... import` re-exports.
    pub(crate) fn binding(&self, module: usize, name: &str) -> Binding<'_> {
        let mut seen = HashSet::new();
        let (mut module, mut name) = (module, name);
        while seen.insert((module, name)) {
            let current = &self.modules[module];
            let model = &current.model;
            let db = model.db();
            let Some(resolution) = self.module_definitions(module, name) else {
                return Binding::Other;
            };
            let [definition] = resolution.definitions() else {
                return Binding::Block(module);
            };
            let scope = ty_python_core::global_scope(db, model.program_file());
            let Some(symbol) = ty_python_core::place_table(db, scope).symbol_id(name) else {
                return Binding::Other;
            };
            // DefinitionResolution identifies values where a name is bound, not
            // whether every path binds it. Block functions have runtime availability guards.
            let guarded = if let DefinitionKind::Function(function) = definition.kind(db) {
                let def = function.node(&current.parsed);
                !current.parsed.suite().iter().any(|stmt| {
                    stmt.as_function_def_stmt()
                        .is_some_and(|top| ptr::eq(top, def))
                })
            } else {
                false
            };
            if !resolution.identifies_all_bindings()
                || (!guarded
                    && ty_python_core::use_def_map(db, scope)
                        .end_of_scope_symbol_bindings(symbol)
                        .as_single()
                        .filter(|binding| binding.kind == BindingKind::Default)
                        .and_then(|binding| binding.binding.definition())
                        != Some(*definition))
            {
                return Binding::Block(module);
            }
            match definition.kind(db) {
                DefinitionKind::Function(function) => {
                    return Binding::Function(module, function.node(&current.parsed));
                }
                DefinitionKind::Class(class) => {
                    return Binding::Class(module, class.node(&current.parsed));
                }
                DefinitionKind::ImportFrom(import) => {
                    let Some(source) = self.source_index(module, import.import(&current.parsed))
                    else {
                        return Binding::External;
                    };
                    (module, name) = (source, import.alias(&current.parsed).name.as_str());
                }
                _ => return Binding::Other,
            }
        }
        Binding::Other
    }
}

#[cfg(test)]
mod tests;
