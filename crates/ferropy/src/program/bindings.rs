use std::{collections::HashSet, ptr};

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{Expr, ExprName, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{
    BindingKind,
    definition::{Definition, DefinitionKind},
};
use ty_python_semantic::{DefinitionResolution, types::Type};

use super::resolution::submodule;
use super::{Module, Program};
use crate::analysis::{
    self,
    aliases::{self, InferredType},
    decorators,
};
use crate::library::{self, Function};

/// What a module's namespace binds a name to once the module has run.
pub(crate) enum Binding<'a> {
    /// A function the program defines, with the module that defines it.
    Function(usize, &'a StmtFunctionDef),
    /// A class the program defines, with the module that defines it.
    Class(usize, &'a StmtClassDef),
    /// A module whose binding is not proven to have one defined end-of-scope value.
    Block(usize),
    /// A function of the standard library that the runtime provides.
    Library(&'static Function),
    /// A module that an import binds.
    Module,
    /// A name imported from outside the program, such as `typing.cast`.
    External,
    /// No function or class: another value, or nothing.
    Other,
}

/// How code finds the function that an expression reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionRead {
    /// By the name that its `def` or an import of it binds.
    Direct,
    /// In a variable, a container, an attribute of an object or a class, or the
    /// result of another expression.
    Stored,
    /// By a name that a `def` binds on some paths and an assignment on others.
    Mixed,
}

impl<'db> Program<'db> {
    /// Return how `expr`, in the module at `module`, finds the function that it
    /// reads.
    pub(crate) fn function_read(&self, module: usize, expr: &Expr) -> FunctionRead {
        match expr {
            Expr::Attribute(attr) => match self.module_of(module, &attr.value) {
                Some(owner) if self.names_function(owner, &attr.attr) => FunctionRead::Direct,
                Some(_) => FunctionRead::Stored,
                None => {
                    let model = &self.modules[module].model;
                    let module = matches!(
                        attr.value.inferred_type(model),
                        Some(Type::ModuleLiteral(_))
                    );
                    if module || analysis::builtin_class(model, &attr.value).is_some() {
                        FunctionRead::Direct
                    } else {
                        FunctionRead::Stored
                    }
                }
            },
            Expr::Name(name) => {
                let Some(reaching) = self.modules[module].model.reaching_definitions(name) else {
                    return FunctionRead::Direct;
                };
                let mut direct = reaching
                    .definitions()
                    .iter()
                    .filter(|definition| !self.overload(**definition))
                    .map(|&definition| self.defines_function(definition, &mut HashSet::new()));
                let Some(first) = direct.next() else {
                    return FunctionRead::Direct;
                };
                match (first, direct.all(|direct| direct == first)) {
                    (_, false) => FunctionRead::Mixed,
                    (true, true) => FunctionRead::Direct,
                    (false, true) => FunctionRead::Stored,
                }
            }
            _ => FunctionRead::Stored,
        }
    }

    /// Report whether an `@overload` signature can bind the name that `name`,
    /// in the module at `module`, reads.
    pub(crate) fn reads_overload(&self, module: usize, name: &ExprName) -> bool {
        let reaching = self.modules[module].model.reaching_definitions(name);
        reaching.is_some_and(|reaching| {
            let mut definitions = reaching.definitions().iter();
            definitions.any(|&definition| self.overload(definition))
        })
    }

    // Report whether `definition` is an `@overload` signature, which the
    // implementation after it replaces.
    fn overload(&self, definition: Definition<'db>) -> bool {
        let db = self.modules[0].model.db();
        let DefinitionKind::Function(function) = definition.kind(db) else {
            return false;
        };
        self.module_index(definition.file(db))
            .is_some_and(|module| {
                let Module { model, parsed, .. } = &self.modules[module];
                decorators::overload(model, function.node(parsed))
            })
    }

    /// Report whether a `def`, or an import of one, can bind `name` in
    /// `module`.
    pub(crate) fn names_function(&self, module: usize, name: &str) -> bool {
        self.reaches_def(module, name, &mut HashSet::new())
    }

    // Report the same after the imports in `seen`, which can form a cycle.
    fn reaches_def<'a>(
        &'a self,
        module: usize,
        name: &'a str,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> bool {
        if !seen.insert((module, name)) {
            return false;
        }
        let Some(resolution) = self.module_definitions(module, name) else {
            return false;
        };
        let mut definitions = resolution.definitions().iter();
        definitions.any(|&definition| self.defines_function(definition, seen))
    }

    // Report whether `definition` is a `def` or an import of one. A
    // definition outside the program counts: a builtin that no code shadows.
    fn defines_function<'a>(
        &'a self,
        definition: Definition<'db>,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> bool {
        let db = self.modules[0].model.db();
        let Some(module) = self.module_index(definition.file(db)) else {
            return true;
        };
        let Module { model, parsed, .. } = &self.modules[module];
        match definition.kind(db) {
            DefinitionKind::Function(function) => {
                !decorators::decorated(self, module, function.node(parsed))
            }
            DefinitionKind::ImportFrom(import) => {
                let alias = import.alias(parsed);
                match self.source_index(module, import.import(parsed)) {
                    Some(source) => self.reaches_def(source, &alias.name, seen),
                    None => matches!(alias.inferred_type(model), Some(Type::FunctionLiteral(_))),
                }
            }
            _ => false,
        }
    }

    /// Report whether `expr`, in the module at `module`, can read a type alias
    /// by the name that its statement or an import of it binds. An alias of a
    /// class of the program does not count, because code can use it as the class.
    pub(crate) fn reads_alias(&self, module: usize, expr: &Expr) -> bool {
        let reads = match expr {
            Expr::Attribute(attr) => self
                .module_of(module, &attr.value)
                .is_some_and(|owner| self.names_alias(owner, &attr.attr)),
            Expr::Name(name) => self.reads_alias_name(module, name),
            _ => false,
        };
        reads && !self.reads_class(module, expr, &mut HashSet::new())
    }

    /// Report whether `expr`, in the module at `module`, names a class of the
    /// program statically: a class statement, an import or an alias of one, or
    /// an attribute of a module that names one. So does an alias of a built-in
    /// class. A variable does not count, even one that holds a class, because
    /// code reads its value at run time.
    pub(crate) fn names_class_statically(&self, module: usize, expr: &Expr) -> bool {
        let model = &self.modules[module].model;
        let statements = match expr {
            Expr::Name(name) => {
                self.reads_alias_name(module, name)
                    || model.reaching_definitions(name).is_some_and(|reaching| {
                        let db = model.db();
                        reaching.definitions().iter().all(|definition| {
                            matches!(
                                definition.kind(db),
                                DefinitionKind::Class(_) | DefinitionKind::ImportFrom(_)
                            )
                        })
                    })
            }
            Expr::Attribute(_) => true,
            _ => false,
        };
        statements && self.reads_class(module, expr, &mut HashSet::new())
    }

    /// Return the name of a built-in class that `expr`, in the module at
    /// `module`, reads through aliases and imports of them, with its module.
    pub(crate) fn aliased_builtin<'a>(
        &'a self,
        module: usize,
        expr: &'a Expr,
    ) -> Option<(usize, &'a Expr)> {
        self.builtin_source(module, expr)
            .filter(|(owner, name)| name.range() != expr.range() || *owner != module)
    }

    /// Return the name of a built-in class that `expr` is or reads, with its
    /// module.
    pub(crate) fn builtin_source<'a>(
        &'a self,
        module: usize,
        expr: &'a Expr,
    ) -> Option<(usize, &'a Expr)> {
        match self.class_source(module, expr, &mut HashSet::new())? {
            ClassSource::Builtin(owner, name) => Some((owner, name)),
            ClassSource::Program => None,
        }
    }

    // Report whether `expr`, in the module at `module`, reads a class.
    fn reads_class<'a>(
        &'a self,
        module: usize,
        expr: &'a Expr,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> bool {
        self.class_source(module, expr, seen).is_some()
    }

    // The class that `expr`, in the module at `module`, reads by its own name or
    // by aliases and imports that lead to it. Each of those must be the only
    // definition of its name and stand at module level, so that no code sees
    // another value.
    fn class_source<'a>(
        &'a self,
        module: usize,
        expr: &'a Expr,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> Option<ClassSource<'a>> {
        let model = &self.modules[module].model;
        if analysis::names_builtin_class(model, expr) {
            return Some(ClassSource::Builtin(module, expr));
        }
        if !matches!(
            expr.inferred_type(model),
            Some(Type::ClassLiteral(_) | Type::GenericAlias(_))
        ) {
            return None;
        }
        match expr {
            Expr::Name(name) => {
                let reaching = model.reaching_definitions(name)?;
                let [definition] = reaching.definitions() else {
                    return None;
                };
                self.defined_class(*definition, &name.id, seen)
            }
            Expr::Attribute(attr) => {
                self.global_class(self.module_of(module, &attr.value)?, &attr.attr, seen)
            }
            _ => None,
        }
    }

    fn global_class<'a>(
        &'a self,
        module: usize,
        name: &'a str,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> Option<ClassSource<'a>> {
        match analysis::global_definitions(&self.modules[module].model, name).as_slice() {
            [definition] => self.defined_class(*definition, name, seen),
            _ => None,
        }
    }

    fn defined_class<'a>(
        &'a self,
        definition: Definition<'db>,
        name: &'a str,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> Option<ClassSource<'a>> {
        let db = self.modules[0].model.db();
        let module = self.module_index(definition.file(db))?;
        let Module { model, parsed, .. } = &self.modules[module];
        if matches!(definition.kind(db), DefinitionKind::Class(_)) {
            return Some(ClassSource::Program);
        }
        if !definition.file_scope(db).is_global() || !seen.insert((module, name)) {
            return None;
        }
        let alone = analysis::global_definitions(model, name).len() == 1;
        match definition.kind(db) {
            DefinitionKind::Class(_) => Some(ClassSource::Program),
            DefinitionKind::ImportFrom(import) if alone => {
                let source = self.source_index(module, import.import(parsed))?;
                self.global_class(source, &import.alias(parsed).name, seen)
            }
            DefinitionKind::Assignment(assignment) if alone => {
                self.class_source(module, assignment.value(parsed), seen)
            }
            DefinitionKind::AnnotatedAssignment(assignment) if alone => {
                self.class_source(module, assignment.value(parsed)?, seen)
            }
            _ => None,
        }
    }

    /// Report the same for a name.
    pub(crate) fn reads_alias_name(&self, module: usize, name: &ExprName) -> bool {
        let reaching = self.modules[module].model.reaching_definitions(name);
        reaching.is_some_and(|reaching| {
            let mut definitions = reaching.definitions().iter();
            definitions.any(|&definition| self.binds_alias(definition))
        })
    }

    /// Report whether `definition` is the statement of a type alias or an
    /// import of one.
    pub(crate) fn binds_alias(&self, definition: Definition<'db>) -> bool {
        self.defines_alias(definition, &mut HashSet::new())
    }

    /// Report whether the statement of a type alias, or an import of one, can
    /// bind `name` in `module`.
    pub(crate) fn names_alias(&self, module: usize, name: &str) -> bool {
        self.reaches_alias(module, name, &mut HashSet::new())
    }

    // Report the same after the imports in `seen`, which can form a cycle.
    fn reaches_alias<'a>(
        &'a self,
        module: usize,
        name: &'a str,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> bool {
        if !seen.insert((module, name)) {
            return false;
        }
        let Module { model, cyclic, .. } = &self.modules[module];
        // A module in an import cycle can read the name before the last
        // statement that binds it runs.
        let definitions = if *cyclic {
            analysis::global_definitions(model, name)
        } else {
            self.module_definitions(module, name)
                .map_or_else(Vec::new, |resolution| resolution.definitions().to_vec())
        };
        let mut definitions = definitions.into_iter();
        definitions.any(|definition| self.defines_alias(definition, seen))
    }

    fn defines_alias<'a>(
        &'a self,
        definition: Definition<'db>,
        seen: &mut HashSet<(usize, &'a str)>,
    ) -> bool {
        let db = self.modules[0].model.db();
        let Some(module) = self.module_index(definition.file(db)) else {
            return false;
        };
        let Module { model, parsed, .. } = &self.modules[module];
        match definition.kind(db) {
            DefinitionKind::TypeAlias(_) => true,
            DefinitionKind::AnnotatedAssignment(assignment) => {
                aliases::declares_alias(model, assignment.annotation(parsed))
            }
            DefinitionKind::Assignment(assignment) => {
                aliases::is_alias(model, assignment.target(parsed), assignment.value(parsed))
            }
            DefinitionKind::ImportFrom(import) => self
                .source_index(module, import.import(parsed))
                .is_some_and(|source| self.reaches_alias(source, &import.alias(parsed).name, seen)),
            _ => false,
        }
    }

    /// Return the code of each definition that can bind what `expr`, in the
    /// module at `module`, reads by a name or as an attribute of a module,
    /// with its module. The definitions that an import leads to count too.
    pub(crate) fn statements(&self, module: usize, expr: &Expr) -> Vec<(usize, TextRange)> {
        let model = &self.modules[module].model;
        let mut pending = match expr {
            Expr::Name(name) => model
                .reaching_definitions(name)
                .map_or_else(Vec::new, |reaching| reaching.definitions().to_vec()),
            Expr::Attribute(attr) => self
                .module_of(module, &attr.value)
                .map_or_else(Vec::new, |owner| {
                    analysis::global_definitions(&self.modules[owner].model, &attr.attr)
                }),
            _ => Vec::new(),
        };
        let db = model.db();
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        while let Some(definition) = pending.pop() {
            let Some(module) = self.module_index(definition.file(db)) else {
                continue;
            };
            let parsed = &self.modules[module].parsed;
            found.push((module, definition.full_range(db, parsed).range()));
            if let DefinitionKind::ImportFrom(import) = definition.kind(db)
                && let Some(source) = self.source_index(module, import.import(parsed))
                && let name = import.alias(parsed).name.as_str()
                && seen.insert((source, name))
            {
                let model = &self.modules[source].model;
                pending.extend(analysis::global_definitions(model, name));
            }
        }
        found
    }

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

    /// Return the function of the standard library that `expr`, in the module
    /// at `module`, names: a builtin, an attribute of a module, or a name that
    /// imports bind on every path. The import can go through other modules of
    /// the program.
    pub(crate) fn library_function(&self, module: usize, expr: &Expr) -> Option<&'static Function> {
        let Module { model, parsed, .. } = &self.modules[module];
        let name = match expr {
            Expr::Name(name) if analysis::builtin(model, expr, &name.id) => {
                return library::function("builtins", &name.id);
            }
            Expr::Name(name) => name,
            Expr::Attribute(attr) => {
                return match self.module_of(module, &attr.value) {
                    Some(owner) => match self.binding(owner, &attr.attr) {
                        Binding::Library(function) => Some(function),
                        _ => None,
                    },
                    None => library::function(&library::module_of(model, &attr.value)?, &attr.attr),
                };
            }
            _ => return None,
        };
        let db = model.db();
        let reaching = model.reaching_definitions(name)?;
        let mut functions = reaching.definitions().iter().map(|definition| {
            let DefinitionKind::ImportFrom(import) = definition.kind(db) else {
                return None;
            };
            let from = import.import(parsed);
            let alias = import.alias(parsed).name.as_str();
            match self.source_index(module, from) {
                Some(source) => match self.binding(source, alias) {
                    Binding::Library(function) => Some(function),
                    _ => None,
                },
                None => library::imported(model, from, alias),
            }
        });
        let first = functions.next()??;
        functions
            .all(|function| function.is_some_and(|function| ptr::eq(function, first)))
            .then_some(first)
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
            // A name that only a `TYPE_CHECKING` block or other dead code binds
            // stays unbound when the module runs.
            if let Some(range) = definition_range(db, *definition, &current.parsed)
                && current.dead.contains(range)
            {
                return Binding::Other;
            }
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
                    let def = function.node(&current.parsed);
                    if decorators::decorated(self, module, def) {
                        return Binding::Other;
                    }
                    return Binding::Function(module, def);
                }
                DefinitionKind::Class(class) => {
                    return Binding::Class(module, class.node(&current.parsed));
                }
                DefinitionKind::ImportFrom(import) => {
                    // Code of a cycle can run between two bindings.
                    if current.cyclic && analysis::global_definitions(model, name).len() > 1 {
                        return Binding::Block(module);
                    }
                    let from = import.import(&current.parsed);
                    let alias = import.alias(&current.parsed).name.as_str();
                    if model
                        .resolve_module(from.module.as_deref(), from.level)
                        .is_some_and(|package| {
                            submodule(model, package, import.alias(&current.parsed)).is_some()
                        })
                    {
                        return Binding::Module;
                    }
                    let Some(source) = self.source_index(module, from) else {
                        return library::imported(model, from, alias)
                            .map_or(Binding::External, Binding::Library);
                    };
                    (module, name) = (source, alias);
                }
                DefinitionKind::Import(_) => return Binding::Module,
                _ => return Binding::Other,
            }
        }
        Binding::Other
    }
}

// Where the class that an expression names comes from.
enum ClassSource<'a> {
    // A class statement of the program.
    Program,
    // A name of a built-in class, in the module at the index.
    Builtin(usize, &'a Expr),
}

/// The code that binds a name, for a `def`, a `class` or an import.
fn definition_range(
    db: &dyn ty_python_core::Db,
    definition: Definition<'_>,
    parsed: &ParsedModuleRef,
) -> Option<TextRange> {
    match definition.kind(db) {
        DefinitionKind::Function(function) => Some(function.node(parsed).range()),
        DefinitionKind::Class(class) => Some(class.node(parsed).range()),
        DefinitionKind::ImportFrom(import) => Some(import.import(parsed).range()),
        DefinitionKind::Import(import) => Some(import.alias(parsed).range()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
