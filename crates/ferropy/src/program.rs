//! Find the first-party modules a program imports, in an order Python can
//! initialize them in, and the import cycles among them.

mod bindings;
mod cycles;
pub(crate) mod doctests;
mod dynamic;
mod imports;
mod resolution;

use std::collections::{HashMap, HashSet};

use ruff_db::{
    files::File,
    parsed::{self, ParsedModuleRef},
    system::{SystemPath, SystemPathBuf},
};
use ruff_python_ast::Stmt;
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{Db as _, SemanticModel};

pub(crate) use bindings::{Binding, FunctionRead};
pub(crate) use dynamic::{Load, loads};
pub(crate) use imports::{
    Reach, bound_name, import_statements, imported_names, imports_type_checking,
    imports_with_doctests, is_type_checking, runtime_imports,
};
pub(crate) use resolution::{Source, stub, stubbed, submodule};

use crate::{
    analysis::{self, classes::Classes, dead::Dead},
    db::TranspilerDb,
    exports,
    rust_type::ClassTable,
    third_party,
};

pub(crate) struct Module<'db> {
    pub(crate) model: SemanticModel<'db>,
    pub(crate) parsed: ParsedModuleRef,
    pub(crate) dead: Dead,
    /// The dotted module name, as `__name__` and error messages spell it.
    pub(crate) name: String,
    /// The path reports print.
    pub(crate) path: SystemPathBuf,
    /// Another import can observe this module before its initializer finishes.
    pub(crate) cyclic: bool,
    /// Module-level names bound by a reachable `lazy import` or `lazy from`.
    pub(crate) lazy_names: HashSet<String>,
    /// Dotted submodule names imported via `lazy import pkg.sub` (without `as`).
    pub(crate) lazy_submodules: HashSet<String>,
}

/// A module that a program starts from, rather than reaches through an import.
pub(crate) struct Root {
    pub(crate) file: File,
    pub(crate) path: SystemPathBuf,
    /// The name the module runs under.
    pub(crate) name: String,
}

/// The entry module and every first-party module it reaches through
/// imports, numbered in the order Python starts initializing them when every
/// import runs in source order. Modules that only another root reaches follow.
pub(crate) struct Program<'db> {
    pub(crate) modules: Vec<Module<'db>>,
    pub(crate) marker_stub: File,
    pub(crate) exports: exports::Selection,
    pub(crate) classes: ClassTable,
    index: HashMap<File, usize>,
    skipped: HashSet<File>,
    cycles: Vec<(usize, TextRange, String)>,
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
        let entry = Root {
            file: entry,
            path: path.to_path_buf(),
            name: name.to_owned(),
        };
        Self::load_roots(db, &[entry], HashSet::new(), runtime_root)
    }

    /// Load each root and the modules it imports as [`Self::load`] does,
    /// except those in `skipped`. The first root is the entry file.
    pub(crate) fn load_roots(
        db: &'db TranspilerDb,
        roots: &[Root],
        skipped: HashSet<File>,
        runtime_root: Option<&SystemPath>,
    ) -> Self {
        let mut program = Self {
            modules: Vec::new(),
            marker_stub: db.marker_file(),
            exports: exports::Selection::Public,
            classes: ClassTable::default(),
            index: HashMap::new(),
            skipped,
            cycles: Vec::new(),
        };
        let mut graph = cycles::Graph::default();
        for root in roots {
            if !program.index.contains_key(&root.file) {
                program.visit(
                    db,
                    root.file,
                    root.name.clone(),
                    root.path.clone(),
                    runtime_root,
                    &mut graph,
                );
            }
        }
        graph.analyze(&mut program);
        program.exports = exports::selection(&program);
        program.classes = Classes::table(&program);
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
        let dead = Dead::in_module(&model, parsed.suite());
        let (lazy_names, lazy_submodules) = lazy_bindings(&model, parsed.suite());
        let index = self.modules.len();
        self.index.insert(file, index);
        self.modules.push(Module {
            model,
            parsed: parsed.clone(),
            dead,
            name,
            path,
            cyclic: false,
            lazy_names,
            lazy_submodules,
        });
        graph.module(index);
        let eager = import_statements(parsed.suite(), Reach::Eager)
            .into_iter()
            .map(Ranged::range)
            .collect::<HashSet<_>>();
        for stmt in import_statements(parsed.suite(), Reach::All) {
            let Module { model, dead, .. } = &self.modules[index];
            // The interpreter may run what ty proves unreachable, and ty
            // types the program with imports the interpreter never runs.
            if analysis::unreachable(model, stmt.range())
                && (runtime_root.is_none() || dead.contains(stmt.range()))
            {
                continue;
            }
            let named = resolution::named(model, stmt);
            let mut modules = resolution::initialized(model, stmt);
            if let Some(root) = runtime_root {
                // ty reserves names such as `typing_extensions` for its own
                // stubs. CPython can still load a local file under that name.
                for resolution::Named { module, .. } in &named {
                    if module
                        .file(db)
                        .is_some_and(|source| source.path(db).is_vendored_path())
                    {
                        modules.extend(third_party::local(db, root, file, module.name(db)));
                    }
                }
                // The interpreter runs the source beside a stub. The build adds
                // that of the native marker itself.
                if modules
                    .iter()
                    .any(|&module| stub(db, module) && module.file(db) != Some(self.marker_stub))
                {
                    modules.extend(resolution::beside_stubs(db, root, model, stmt));
                }
            }
            for module in modules {
                // The import that reaches a stub is rejected.
                let Some(file) = module
                    .file(db)
                    .filter(|file| !file.is_stub(db) && !self.skipped.contains(file))
                else {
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
                    && (!parent
                        || named
                            .iter()
                            .any(|named| named.module.file(db) == Some(file)))
                {
                    graph.import(index, target);
                }
            }
            for resolution::Named {
                module,
                range,
                reexport,
            } in named
            {
                // Importing the entry module is rejected on its own.
                let Some(&target) = module.file(db).and_then(|file| self.index.get(&file)) else {
                    continue;
                };
                if target == index && target != 0 {
                    graph.import(index, index);
                } else if target != 0 && !reexport && eager.contains(&stmt.range()) {
                    graph.eager_import(index, target, range);
                }
            }
        }
    }
}

fn lazy_bindings(model: &SemanticModel, suite: &[Stmt]) -> (HashSet<String>, HashSet<String>) {
    let mut names = HashSet::new();
    let mut submodules = HashSet::new();
    for stmt in import_statements(suite, Reach::Namespace) {
        if analysis::unreachable(model, stmt.range()) {
            continue;
        }
        match stmt {
            Stmt::Import(import) if import.is_lazy => {
                for alias in &import.names {
                    names.insert(bound_name(alias, false).to_owned());
                    if alias.asname.is_none() && alias.name.contains('.') {
                        let mut dotted = String::new();
                        for (index, part) in alias.name.split('.').enumerate() {
                            if index > 0 {
                                dotted.push('.');
                            }
                            dotted.push_str(part);
                            if index > 0 {
                                submodules.insert(dotted.clone());
                            }
                        }
                    }
                }
            }
            Stmt::ImportFrom(import) if import.is_lazy => {
                for alias in &import.names {
                    names.insert(bound_name(alias, true).to_owned());
                }
            }
            _ => {}
        }
    }
    (names, submodules)
}
