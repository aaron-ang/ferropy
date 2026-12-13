//! Find the first-party modules a program imports, in the order Python
//! initializes them, and the import cycles among them.

use std::collections::{HashMap, HashSet};

use ruff_db::{
    files::File,
    parsed::{self, ParsedModuleRef},
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef, StmtImportFrom};
use ruff_text_size::{Ranged, TextRange};
use ty_module_resolver::{Module as ResolvedModule, ModuleName, SearchPath};
use ty_python_semantic::{Db as _, HasType, SemanticModel, types::Type};

use crate::analysis;
use crate::db::TranspilerDb;
use crate::diagnostics::Report;
use crate::syntax::Unsupported;

/// A first-party module of the program.
pub(crate) struct Module<'db> {
    pub(crate) model: SemanticModel<'db>,
    pub(crate) parsed: ParsedModuleRef,
    /// The dotted module name, as `__name__` and error messages spell it.
    pub(crate) name: String,
    /// The path reports print.
    pub(crate) path: SystemPathBuf,
}

/// The entry module and every first-party module it reaches through
/// top-level imports, numbered in the order Python starts initializing them.
pub(crate) struct Program<'db> {
    pub(crate) modules: Vec<Module<'db>>,
    index: HashMap<File, usize>,
    // Each import cycle, with the module and range of the import that
    // closes it.
    cycles: Vec<(usize, TextRange, String)>,
}

/// Where an import statement finds a module.
pub(crate) enum Source {
    /// `typing` or `__future__`, which have no effect a program can observe.
    Inert,
    /// A module the program transpiles.
    FirstParty,
    /// The entry module, which Python would run a second time as a new module.
    Entry,
    /// A first-party stub file, which describes a module without its code.
    Stub(String),
    /// A module outside the source root, such as the standard library.
    External(String),
    /// ty reports the unresolved import.
    Unresolved,
}

impl<'db> Program<'db> {
    /// Load the entry file and the modules it imports, depth first, as
    /// Python initializes them.
    pub(crate) fn load(db: &'db TranspilerDb, entry: File, path: &SystemPath) -> Self {
        let mut program = Self {
            modules: Vec::new(),
            index: HashMap::new(),
            cycles: Vec::new(),
        };
        let mut stack = Vec::new();
        let mut seen = HashSet::new();
        program.visit(
            db,
            entry,
            "__main__".to_owned(),
            path.to_path_buf(),
            &mut stack,
            &mut seen,
        );
        program
    }

    // Load a module and, statement by statement, the modules it imports.
    // An import of a module still on `stack` closes a cycle.
    fn visit(
        &mut self,
        db: &'db TranspilerDb,
        file: File,
        name: String,
        path: SystemPathBuf,
        stack: &mut Vec<usize>,
        seen: &mut HashSet<Vec<usize>>,
    ) {
        let model = SemanticModel::new(db, db.program_file(file));
        let parsed = parsed::parsed_module(db, model.python_file()).load(db);
        let index = self.modules.len();
        self.index.insert(file, index);
        self.modules.push(Module {
            model,
            parsed: parsed.clone(),
            name,
            path,
        });
        stack.push(index);
        for stmt in parsed.suite() {
            let model = &self.modules[index].model;
            if analysis::unreachable(model, stmt.range()) {
                continue;
            }
            let named = named(model, stmt);
            for module in initialized(model, stmt) {
                // The import that reaches a stub is rejected.
                let Some(file) = module.file(db).filter(|file| !file.is_stub(db)) else {
                    continue;
                };
                if !self.index.contains_key(&file) {
                    let path = file.path(db).as_system_path().map_or_else(
                        || SystemPathBuf::from(file.path(db).as_str()),
                        SystemPath::to_path_buf,
                    );
                    self.visit(db, file, module.name(db).to_string(), path, stack, seen);
                }
            }
            for (module, range) in named {
                // Importing the entry module is rejected on its own.
                let Some(&target) = module.file(db).and_then(|file| self.index.get(&file)) else {
                    continue;
                };
                if target == 0 || target == index {
                    continue;
                }
                let Some(start) = stack.iter().position(|&open| open == target) else {
                    continue;
                };
                let cycle = stack[start..].to_vec();
                if seen.insert(cycle.clone()) {
                    let path = cycle
                        .iter()
                        .chain([&target])
                        .map(|&module| format!("`{}`", self.modules[module].name))
                        .collect::<Vec<_>>();
                    let construct = format!("import cycle ({})", path.join(" -> "));
                    self.cycles.push((index, range, construct));
                }
            }
        }
        stack.pop();
    }

    /// Return the other modules an import statement in `module` initializes,
    /// in order.
    pub(crate) fn imports(&self, module: usize, stmt: &Stmt) -> Vec<usize> {
        let model = &self.modules[module].model;
        let mut found = Vec::new();
        for imported in initialized(model, stmt) {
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
        if level == 0 && matches!(name, Some("typing" | "__future__")) {
            return Source::Inert;
        }
        let model = &self.modules[module].model;
        let db = model.db();
        let Some(resolved) = model.resolve_module(name, level) else {
            return Source::Unresolved;
        };
        if !first_party(db, resolved) {
            return Source::External(resolved.name(db).to_string());
        }
        // ty types the program against a stub, not the code it describes.
        if let Some(module) = chain(model, resolved.name(db))
            .into_iter()
            .find(|&module| stub(db, module))
        {
            return Source::Stub(module.name(db).to_string());
        }
        match resolved.file(db).and_then(|file| self.index.get(&file)) {
            Some(0) => Source::Entry,
            _ => Source::FirstParty,
        }
    }

    /// Return the program module that `from ... import` reads names from.
    pub(crate) fn source_index(&self, module: usize, import: &StmtImportFrom) -> Option<usize> {
        let model = &self.modules[module].model;
        let resolved = model.resolve_module(import.module.as_deref(), import.level)?;
        self.index.get(&resolved.file(model.db())?).copied()
    }

    /// Return the program module that `expr` evaluates to, if any.
    pub(crate) fn module_of(&self, module: usize, expr: &Expr) -> Option<usize> {
        let model = &self.modules[module].model;
        let Some(Type::ModuleLiteral(literal)) = expr.inferred_type(model) else {
            return None;
        };
        let file = literal.module(model.db()).file(model.db())?;
        self.index.get(&file).copied()
    }

    /// Return the module and definition of the function that `name` names in
    /// `module`'s namespace, following `from ... import` re-exports.
    pub(crate) fn function(&self, module: usize, name: &str) -> Option<(usize, &StmtFunctionDef)> {
        let mut seen = HashSet::new();
        let (mut module, mut name) = (module, name);
        while seen.insert((module, name)) {
            let current = &self.modules[module];
            let mut next = None;
            for stmt in current.parsed.suite() {
                match stmt {
                    Stmt::FunctionDef(def) if def.name.as_str() == name => {
                        return Some((module, def));
                    }
                    Stmt::ImportFrom(import) => {
                        let alias = import.names.iter().find(|alias| {
                            alias.asname.as_ref().unwrap_or(&alias.name).as_str() == name
                        });
                        if let Some(alias) = alias
                            && let Some(source) = current
                                .model
                                .resolve_module(import.module.as_deref(), import.level)
                                .and_then(|m| m.file(current.model.db()))
                                .and_then(|file| self.index.get(&file))
                        {
                            next = Some((*source, alias.name.as_str()));
                        }
                    }
                    _ => {}
                }
            }
            (module, name) = next?;
        }
        None
    }

    /// Report each first-party import cycle once, at the import that
    /// closes it.
    pub(crate) fn check_cycles(&self, report: &mut Report) {
        for (module, range, construct) in &self.cycles {
            report.add(
                self.modules[*module].model.file(),
                *range,
                "import-cycle",
                Unsupported::new(construct.clone(), false).message(),
            );
        }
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
// submodules. A name that `from` imports is a submodule when ty types it as
// a module.
fn initialized<'db>(model: &SemanticModel<'db>, stmt: &Stmt) -> Vec<ResolvedModule<'db>> {
    let db = model.db();
    let mut found = Vec::new();
    let mut add = |name: &ModuleName| found.extend(chain(model, name));
    match stmt {
        Stmt::Import(import) => {
            for alias in &import.names {
                if let Some(name) = ModuleName::new(&alias.name) {
                    add(&name);
                }
            }
        }
        Stmt::ImportFrom(import) => {
            if let Some(module) = model.resolve_module(import.module.as_deref(), import.level) {
                add(module.name(db));
                for alias in &import.names {
                    if let Some(Type::ModuleLiteral(literal)) = alias.inferred_type(model) {
                        add(literal.module(db).name(db));
                    }
                }
            }
        }
        _ => {}
    }
    found
}

// The modules an import statement names, with the range that names each: an
// imported module, or the module a `from` import reads a value from.
fn named<'db>(model: &SemanticModel<'db>, stmt: &Stmt) -> Vec<(ResolvedModule<'db>, TextRange)> {
    let mut found = Vec::new();
    match stmt {
        Stmt::Import(import) => {
            for alias in &import.names {
                if let Some(module) = model.resolve_module(Some(&alias.name), 0) {
                    found.push((module, alias.range()));
                }
            }
        }
        Stmt::ImportFrom(import) => {
            for alias in &import.names {
                match alias.inferred_type(model) {
                    Some(Type::ModuleLiteral(literal)) => {
                        found.push((literal.module(model.db()), alias.range()));
                    }
                    _ => {
                        if let Some(module) =
                            model.resolve_module(import.module.as_deref(), import.level)
                        {
                            found.push((module, alias.range()));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    found
}
