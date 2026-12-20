//! Find the first-party modules a program imports, in an order Python can
//! initialize them in, and the import cycles among them.

mod cycles;
pub(crate) mod doctests;

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    mem, slice,
};

use ruff_db::{
    files::File,
    parsed::{self, ParsedModuleRef},
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::{
    Alias, Expr, PythonVersion, Stmt, StmtFunctionDef, StmtImportFrom,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_module_resolver::{Module as ResolvedModule, ModuleName, SearchPath};
use ty_python_semantic::{Db as _, HasType, SemanticModel, types::Type};

use crate::db::TranspilerDb;
use crate::diagnostics::Report;
use crate::syntax::Unsupported;
use crate::{analysis, exports, third_party};

pub(crate) struct Module<'db> {
    pub(crate) model: SemanticModel<'db>,
    pub(crate) parsed: ParsedModuleRef,
    /// The dotted module name, as `__name__` and error messages spell it.
    pub(crate) name: String,
    /// The path reports print.
    pub(crate) path: SystemPathBuf,
    /// Another import can observe this module before its initializer finishes.
    pub(crate) cyclic: bool,
}

/// The entry module and every first-party module it reaches through
/// imports, numbered in the order Python starts initializing them when every
/// import runs in source order.
pub(crate) struct Program<'db> {
    pub(crate) modules: Vec<Module<'db>>,
    pub(crate) export_stub: File,
    pub(crate) explicit_exports: HashSet<TextSize>,
    index: HashMap<File, usize>,
    cycles: Vec<(usize, TextRange, String)>,
}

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
    /// A module outside the source root, such as the standard library.
    External(String),
    /// ty reports the unresolved import.
    Unresolved,
}

/// What a module's namespace binds a name to once the module has run.
pub(crate) enum Binding<'a> {
    /// A function the program defines, with the module that defines it.
    Function(usize, &'a StmtFunctionDef),
    /// A module that binds the name by an import in a block, so its value
    /// depends on the path the module took.
    Block(usize),
    /// A name imported from outside the program, such as `typing.cast`.
    External,
    /// No function: another value, or nothing.
    Other,
}

impl<'db> Program<'db> {
    /// Load the entry file, named `name`, and the modules it imports, depth
    /// first, as Python initializes them. For fallback, `runtime_root` points to
    /// the program directory where a local file can shadow a vendored stub.
    pub(crate) fn load(
        db: &'db TranspilerDb,
        entry: File,
        path: &SystemPath,
        name: &str,
        runtime_root: Option<&SystemPath>,
    ) -> Self {
        let mut program = Self {
            modules: Vec::new(),
            export_stub: db.export_file(),
            explicit_exports: HashSet::new(),
            index: HashMap::new(),
            cycles: Vec::new(),
        };
        let mut graph = cycles::Graph::default();
        program.visit(
            db,
            entry,
            name.to_owned(),
            path.to_path_buf(),
            runtime_root,
            &mut graph,
        );
        graph.analyze(&mut program);
        program.explicit_exports = program.modules[0]
            .parsed
            .suite()
            .iter()
            .filter_map(|stmt| {
                let Stmt::FunctionDef(def) = stmt else {
                    return None;
                };
                exports::marked(&program, 0, def).then(|| def.name.range().start())
            })
            .collect();
        program
    }

    // Load a module and, import by import, the modules it imports, including
    // the imports in blocks and functions. An import of a module still on
    // the loader's stack closes a cycle, even when it runs only in a function.
    // Rejecting every such cycle would ensure no module runs while another
    // is partly initialized, but would also reject safe deferred imports.
    // Record both graphs and check them independently after loading.
    fn visit(
        &mut self,
        db: &'db TranspilerDb,
        file: File,
        name: String,
        path: SystemPathBuf,
        runtime_root: Option<&SystemPath>,
        graph: &mut cycles::Graph,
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
            cyclic: false,
        });
        graph.importers.push(Vec::new());
        graph.eager.push(Vec::new());
        let eager = import_statements(parsed.suite(), Reach::Eager)
            .into_iter()
            .map(Ranged::range)
            .collect::<HashSet<_>>();
        for stmt in import_statements(parsed.suite(), Reach::All) {
            let model = &self.modules[index].model;
            if analysis::unreachable(model, stmt.range()) {
                continue;
            }
            let named = named(model, stmt);
            let mut modules = initialized(model, stmt);
            if let Some(root) = runtime_root {
                // ty reserves names such as `typing_extensions` for its own
                // stubs. CPython can still load a local file under that name.
                for (module, _) in &named {
                    if module
                        .file(db)
                        .is_some_and(|source| source.path(db).is_vendored_path())
                    {
                        modules.extend(third_party::local(db, root, file, module.name(db)));
                    }
                }
            }
            for module in modules {
                // The import that reaches a stub is rejected.
                let Some(file) = module.file(db).filter(|file| !file.is_stub(db)) else {
                    continue;
                };
                if !self.index.contains_key(&file) {
                    let path = file.path(db).as_system_path().map_or_else(
                        || SystemPathBuf::from(file.path(db).as_str()),
                        SystemPath::to_path_buf,
                    );
                    self.visit(
                        db,
                        file,
                        module.name(db).to_string(),
                        path,
                        runtime_root,
                        graph,
                    );
                }
                let target = self.index[&file];
                // A submodule's package is already loaded or running. The
                // implicit parent lookup cannot start it again and exposes
                // no binding. Count it only when explicitly named.
                let parent = self.modules[index]
                    .name
                    .strip_prefix(&self.modules[target].name)
                    .is_some_and(|rest| rest.starts_with('.'));
                if target != 0
                    && target != index
                    && (!parent || named.iter().any(|(m, _)| m.file(db) == Some(file)))
                {
                    graph.importers[target].push(index);
                }
            }
            for (module, range) in named {
                // Importing the entry module is rejected on its own.
                let Some(&target) = module.file(db).and_then(|file| self.index.get(&file)) else {
                    continue;
                };
                if target == index && target != 0 {
                    self.modules[index].cyclic = true;
                } else if target != 0 && eager.contains(&stmt.range()) {
                    graph.eager[index].push((target, range));
                }
            }
        }
        graph.finished.push(index);
    }

    /// Return the other modules an import statement in `module` initializes,
    /// in order. Each plain import binds its alias before the next one runs.
    pub(crate) fn import_alias(&self, module: usize, alias: &Alias) -> Vec<usize> {
        self.indices(module, alias_chain(&self.modules[module].model, alias))
    }

    pub(crate) fn import_from(&self, module: usize, import: &StmtImportFrom) -> Vec<usize> {
        self.indices(module, from_chain(&self.modules[module].model, import))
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
        if level == 0 && matches!(name, Some("typing" | "__future__")) {
            return Source::Inert;
        }
        let model = &self.modules[module].model;
        let db = model.db();
        let Some(resolved) = model.resolve_module(name, level) else {
            return Source::Unresolved;
        };
        if resolved.file(db) == Some(self.export_stub) {
            return Source::Inert;
        }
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
            match last {
                Some(Err(next)) => (module, name) = next,
                Some(Ok(found)) => return found,
                None => return Binding::Other,
            }
        }
        Binding::Other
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

/// Which nested import statements [`import_statements`] returns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Those that bind names in the module's namespace, outside functions
    /// and classes.
    Namespace,
    /// Those that run when the module runs, in class bodies too.
    Eager,
    /// Those in function bodies too.
    All,
    /// Those in function bodies too, except under `if TYPE_CHECKING:`, which
    /// only type checkers run.
    Runtime,
}

/// Return the import statements in `body` and the blocks nested in it, in
/// source order, as far as `reach` goes.
pub(crate) fn import_statements(body: &[Stmt], reach: Reach) -> Vec<&Stmt> {
    walk_imports(body, reach)
        .into_iter()
        .map(|(stmt, _)| stmt)
        .collect()
}

/// Return the import statements in `body` that [`Reach::Runtime`] reaches,
/// then those of the doctest examples in its docstrings if the program runs
/// them, on the release `doctests` gives, each with the range of its
/// docstring.
pub(crate) fn imports_with_doctests(
    body: &[Stmt],
    doctests: Option<PythonVersion>,
) -> Vec<(Cow<'_, Stmt>, Option<TextRange>)> {
    let doctests = match doctests {
        Some(version) => doctests::imports(body, version),
        None => Vec::new(),
    };
    let doctests = doctests
        .into_iter()
        .map(|(stmt, range)| (Cow::Owned(stmt), Some(range)));
    import_statements(body, Reach::Runtime)
        .into_iter()
        .map(|stmt| (Cow::Borrowed(stmt), None))
        .chain(doctests)
        .collect()
}

/// Return the import statements in `body` that [`Reach::Runtime`] reaches,
/// each with whether it runs only when a function is called.
pub(crate) fn runtime_imports(body: &[Stmt]) -> Vec<(&Stmt, bool)> {
    walk_imports(body, Reach::Runtime)
}

fn walk_imports(body: &[Stmt], reach: Reach) -> Vec<(&Stmt, bool)> {
    struct Imports<'a> {
        found: Vec<(&'a Stmt, bool)>,
        reach: Reach,
        deferred: bool,
    }
    impl<'a> Visitor<'a> for Imports<'a> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::Import(_) | Stmt::ImportFrom(_) => self.found.push((stmt, self.deferred)),
                Stmt::ClassDef(_) if self.reach == Reach::Namespace => {}
                Stmt::FunctionDef(_) if matches!(self.reach, Reach::Namespace | Reach::Eager) => {}
                Stmt::FunctionDef(_) => {
                    let deferred = mem::replace(&mut self.deferred, true);
                    visitor::walk_stmt(self, stmt);
                    self.deferred = deferred;
                }
                Stmt::If(block)
                    if self.reach == Reach::Runtime && is_type_checking(&block.test) =>
                {
                    for clause in &block.elif_else_clauses {
                        self.visit_elif_else_clause(clause);
                    }
                }
                _ => visitor::walk_stmt(self, stmt),
            }
        }

        // Expressions hold no statements.
        fn visit_expr(&mut self, _: &'a Expr) {}
    }
    let mut imports = Imports {
        found: Vec::new(),
        reach,
        deferred: false,
    };
    imports.visit_body(body);
    imports.found
}

/// Report whether `test` is `TYPE_CHECKING` or `<module>.TYPE_CHECKING`, by
/// name alone, as ty recognizes it.
pub(crate) fn is_type_checking(test: &Expr) -> bool {
    match test {
        Expr::Name(name) => name.id == "TYPE_CHECKING",
        Expr::Attribute(attribute) => attribute.attr.as_str() == "TYPE_CHECKING",
        _ => false,
    }
}

/// Report whether `alias` in `import` names `typing.TYPE_CHECKING`, which is
/// `False` at runtime.
pub(crate) fn imports_type_checking(import: &StmtImportFrom, alias: &Alias) -> bool {
    import.level == 0
        && import.module.as_deref() == Some("typing")
        && alias.name.as_str() == "TYPE_CHECKING"
}

/// Return the name an import alias binds: `import a.b` binds `a`.
pub(crate) fn bound_name(alias: &Alias, from: bool) -> &str {
    match &alias.asname {
        Some(name) => name.as_str(),
        None if from => alias.name.as_str(),
        None => alias.name.split('.').next().unwrap_or_default(),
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
        if let Some(Type::ModuleLiteral(literal)) = alias.inferred_type(model) {
            found.extend(chain(model, literal.module(db).name(db)));
        }
    }
    found
}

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

#[cfg(test)]
mod tests;
