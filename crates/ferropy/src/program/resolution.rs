use ruff_db::{files::File, system::SystemPath};
use ruff_python_ast::{Alias, Expr, Stmt, StmtImportFrom};
use ruff_text_size::{Ranged as _, TextRange};
use ty_module_resolver::{ImportingFile, Module as ResolvedModule, ModuleName, SearchPath};
use ty_python_semantic::{SemanticModel, types::Type};

use super::{Program, imports::imported_names};

use crate::{analysis::aliases::InferredType, db::TranspilerDb, library, third_party};

/// Where an import statement finds a module.
pub(crate) enum Source {
    /// A type-checking or compiler marker module with no native runtime effects.
    Inert,
    /// A module the program transpiles.
    FirstParty,
    /// The entry module, which Python would run a second time as a new module.
    Entry,
    /// A first-party stub file, which describes a module without its code.
    Stub(String),
    /// A first-party module that does not parse, which the program leaves out.
    Skipped(String),
    /// A standard library module that the runtime provides names of.
    Library(String),
    /// A module outside the source root, such as the standard library.
    External(String),
    /// ty reports the unresolved import.
    Unresolved,
}

impl<'db> Program<'db> {
    pub(crate) fn relative_module_path(
        &self,
        module: usize,
        root: &SystemPath,
    ) -> Option<&SystemPath> {
        let model = &self.modules[module].model;
        model
            .file()
            .path(model.db())
            .as_system_path()?
            .strip_prefix(root)
            .ok()
    }

    /// Return the other modules an import statement in `module` initializes,
    /// in order. Each plain import binds its alias before the next one runs.
    pub(crate) fn import_alias(&self, module: usize, alias: &Alias) -> Vec<usize> {
        self.indices(module, alias_chain(&self.modules[module].model, alias))
    }

    /// Return the top-level module that `alias` binds when importing a dotted
    /// name without `as`, as `lazy import pkg.sub` initializes only `pkg` on
    /// first read of `pkg`.
    pub(crate) fn import_top_level(&self, module: usize, alias: &Alias) -> Vec<usize> {
        let top = super::bound_name(alias, false);
        let model = &self.modules[module].model;
        let imports = ModuleName::new(top).map_or_else(Vec::new, |name| chain(model, &name));
        self.indices(module, imports)
    }

    pub(crate) fn import_from(&self, module: usize, import: &StmtImportFrom) -> Vec<usize> {
        self.indices(module, from_chain(&self.modules[module].model, import))
    }

    /// Return the modules that one alias of `from ... import` initializes, in
    /// order, without initializing sibling submodules in the same statement.
    pub(crate) fn import_from_alias(
        &self,
        module: usize,
        import: &StmtImportFrom,
        alias: &Alias,
    ) -> Vec<usize> {
        let model = &self.modules[module].model;
        let db = model.db();
        let Some(base) = model.resolve_module(import.module.as_deref(), import.level) else {
            return Vec::new();
        };
        let mut found = chain(model, base.name(db));
        if let Some(sub) = submodule(model, base, alias) {
            found.extend(chain(model, sub.name(db)));
        }
        self.indices(module, found)
    }

    fn indices(&self, module: usize, imports: Vec<ResolvedModule<'db>>) -> Vec<usize> {
        let model = &self.modules[module].model;
        let mut found = Vec::new();
        for imported in imports {
            if let Some(&index) = imported.file(model.db()).and_then(|f| self.index.get(&f))
                && index != module
                && !found.contains(&index)
            {
                found.push(index);
            }
        }
        found
    }

    /// Classify the module that `import name` or `from name import ...`
    /// names in `module`.
    pub(crate) fn source(&self, module: usize, name: Option<&str>, level: u32) -> Source {
        if level == 0 && matches!(name, Some("typing" | "collections.abc" | "__future__")) {
            return Source::Inert;
        }
        let model = &self.modules[module].model;
        let db = model.db();
        let Some(resolved) = model.resolve_module(name, level) else {
            return Source::Unresolved;
        };
        if resolved.file(db) == Some(self.marker_stub) {
            return Source::Inert;
        }
        if !first_party(db, resolved) {
            return library::standard(model, resolved).map_or_else(
                || Source::External(resolved.name(db).to_string()),
                Source::Library,
            );
        }
        // ty types the program against a stub, not the code it describes.
        if let Some(module) = chain(model, resolved.name(db))
            .into_iter()
            .find(|&module| stub(db, module))
        {
            return Source::Stub(module.name(db).to_string());
        }
        if let Some(module) = chain(model, resolved.name(db))
            .into_iter()
            .find(|&module| self.skips(db, module))
        {
            return Source::Skipped(module.name(db).to_string());
        }
        match resolved.file(db).and_then(|file| self.index.get(&file)) {
            Some(0) => Source::Entry,
            _ => Source::FirstParty,
        }
    }

    /// Report whether the program leaves out a module that does not parse.
    pub(crate) fn skips(&self, db: &dyn ty_module_resolver::Db, module: ResolvedModule) -> bool {
        module
            .file(db)
            .is_some_and(|file| self.skipped.contains(&file))
    }

    /// Return the program module of `file`, if any.
    pub(crate) fn module_index(&self, file: File) -> Option<usize> {
        self.index.get(&file).copied()
    }

    /// Return the program module that `from ... import` reads names from.
    pub(crate) fn source_index(&self, module: usize, import: &StmtImportFrom) -> Option<usize> {
        let model = &self.modules[module].model;
        let resolved = model.resolve_module(import.module.as_deref(), import.level)?;
        self.module_index(resolved.file(model.db())?)
    }

    /// Return the program module that `expr` evaluates to, if any.
    pub(crate) fn module_of(&self, module: usize, expr: &Expr) -> Option<usize> {
        let model = &self.modules[module].model;
        let Some(Type::ModuleLiteral(literal)) = expr.inferred_type(model) else {
            return None;
        };
        self.module_index(literal.module(model.db()).file(model.db())?)
    }
}

fn first_party(db: &dyn ty_module_resolver::Db, module: ResolvedModule) -> bool {
    module
        .search_path(db)
        .is_some_and(SearchPath::is_first_party)
}

/// Report whether ty resolves a module to a first-party stub file.
pub(crate) fn stub(db: &dyn ty_module_resolver::Db, module: ResolvedModule) -> bool {
    first_party(db, module) && module.file(db).is_some_and(|file| file.is_stub(db))
}

/// Return the modules with source that the interpreter imports for `stmt`,
/// where ty reads stubs.
pub(super) fn beside_stubs<'db>(
    db: &'db TranspilerDb,
    root: &SystemPath,
    model: &SemanticModel<'db>,
    stmt: &Stmt,
) -> Vec<ResolvedModule<'db>> {
    let file = model.file();
    let local = |name: &ModuleName| third_party::local(db, root, file, name);
    // `from package import name` imports a submodule only if the package does
    // not bind the name. In the package's own source, the import may itself be
    // what binds it.
    let bound = |name: &ModuleName| {
        let Stmt::ImportFrom(import) = stmt else {
            return false;
        };
        let importing = ImportingFile::File(file, db.program().resolver_environment(db));
        let Ok(package) = ModuleName::from_import_statement(db, importing, import) else {
            return false;
        };
        name.parent().as_ref() == Some(&package)
            && local(&package)
                .filter(|package| package.file(db) != Some(file))
                .and_then(|package| {
                    let name = name.components().next_back()?;
                    model.definitions_for_module_global(package, name)
                })
                .is_some_and(|resolution| {
                    resolution.identifies_all_bindings() && !resolution.definitions().is_empty()
                })
    };
    imported_names(db, file, stmt)
        .iter()
        .filter(|name| !bound(name))
        .filter_map(local)
        .collect()
}

/// Report whether ty reaches a module through a first-party stub file: its
/// own or one of its packages'.
pub(crate) fn stubbed(model: &SemanticModel, module: ResolvedModule) -> bool {
    chain(model, module.name(model.db()))
        .into_iter()
        .any(|module| stub(model.db(), module))
}

// A module and its packages, each package first, that are first-party. The
// chain ends at a stub, whose import is rejected, so the modules below it
// are not part of the program.
fn chain<'db>(model: &SemanticModel<'db>, name: &ModuleName) -> Vec<ResolvedModule<'db>> {
    let db = model.db();
    let mut ancestors = name.ancestors().collect::<Vec<_>>();
    ancestors.reverse();
    let mut found = Vec::new();
    for ancestor in ancestors {
        let Some(module) = model.resolve_module(Some(ancestor.as_str()), 0) else {
            continue;
        };
        if first_party(db, module) {
            found.push(module);
            if stub(db, module) {
                break;
            }
        }
    }
    found
}

// The first-party modules that `stmt` initializes, each package before its
// submodules.
pub(super) fn initialized<'db>(
    model: &SemanticModel<'db>,
    stmt: &Stmt,
) -> Vec<ResolvedModule<'db>> {
    match stmt {
        Stmt::Import(import) => import
            .names
            .iter()
            .flat_map(|alias| alias_chain(model, alias))
            .collect(),
        Stmt::ImportFrom(import) => from_chain(model, import),
        _ => Vec::new(),
    }
}

fn alias_chain<'db>(model: &SemanticModel<'db>, alias: &Alias) -> Vec<ResolvedModule<'db>> {
    ModuleName::new(&alias.name).map_or_else(Vec::new, |name| chain(model, &name))
}

fn from_chain<'db>(
    model: &SemanticModel<'db>,
    import: &StmtImportFrom,
) -> Vec<ResolvedModule<'db>> {
    let db = model.db();
    let Some(module) = model.resolve_module(import.module.as_deref(), import.level) else {
        return Vec::new();
    };
    let mut found = chain(model, module.name(db));
    for alias in &import.names {
        if let Some(submodule) = submodule(model, module, alias) {
            found.extend(chain(model, submodule.name(db)));
        }
    }
    found
}

/// Return the submodule of `package` that `from package import alias` runs.
/// Any other module that it can name is a value that `package` binds.
pub(crate) fn submodule<'db>(
    model: &SemanticModel<'db>,
    package: ResolvedModule<'db>,
    alias: &Alias,
) -> Option<ResolvedModule<'db>> {
    let db = model.db();
    let Some(Type::ModuleLiteral(literal)) = alias.inferred_type(model) else {
        return None;
    };
    let module = literal.module(db);
    let name = format!("{}.{}", package.name(db), alias.name);
    (module.name(db).as_str() == name).then_some(module)
}

/// A module that an import names.
pub(super) struct Named<'db> {
    pub(super) module: ResolvedModule<'db>,
    pub(super) range: TextRange,
    /// Whether the import takes another module that `module` binds. The
    /// emitter checks that binding, so the import may be part of a cycle.
    pub(super) reexport: bool,
}

pub(super) fn named<'db>(model: &SemanticModel<'db>, stmt: &Stmt) -> Vec<Named<'db>> {
    let mut found = Vec::new();
    match stmt {
        Stmt::Import(import) => {
            for alias in &import.names {
                if let Some(module) = model.resolve_module(Some(&alias.name), 0) {
                    found.push(Named {
                        module,
                        range: alias.range(),
                        reexport: false,
                    });
                }
            }
        }
        Stmt::ImportFrom(import) => {
            if let Some(module) = model.resolve_module(import.module.as_deref(), import.level) {
                for alias in &import.names {
                    let submodule = submodule(model, module, alias);
                    let literal = alias.inferred_type(model);
                    found.push(Named {
                        module: submodule.unwrap_or(module),
                        range: alias.range(),
                        reexport: submodule.is_none()
                            && matches!(literal, Some(Type::ModuleLiteral(_))),
                    });
                }
            }
        }
        _ => {}
    }
    found
}
