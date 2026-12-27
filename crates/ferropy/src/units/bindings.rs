use std::collections::{BTreeSet, HashMap};

use ruff_db::source;
use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprContext, ExprName, ExprRef, Stmt, StmtImportFrom,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{
    FileScopeId, SemanticIndex, definition::DefinitionKind, place::ScopedPlaceId,
    static_dunder_all, symbol::Symbol,
};
use ty_python_semantic::types::Type;

use super::{Layout, Piece};
use crate::analysis::{self, aliases::InferredType, dead::Dead};
use crate::program::{Module, Program};

/// A unit that may bind a name, with the code through which it may, such as
/// a `*` import from outside the program, if it is not known to.
type Owner = (usize, Option<String>);

/// The units that may bind each global, by module and name.
#[derive(Default)]
pub(super) struct Owners {
    units: HashMap<(usize, String), Vec<Owner>>,
    /// For each module, the units that may bind any of its names, with the
    /// code as written: top levels through `*` imports from outside the
    /// program, and units through `setattr` or `delattr` with a computed
    /// name.
    stars: HashMap<usize, Vec<(usize, String)>>,
}

impl Owners {
    /// The units that may bind `name` in `module`, each with the code
    /// through which it may, if it is not known to.
    pub(super) fn get(&self, module: usize, name: &str) -> Vec<(usize, Option<&str>)> {
        let known = self.units.get(&(module, name.to_owned()));
        let mut units: Vec<_> = known
            .into_iter()
            .flatten()
            .map(|(unit, star)| (*unit, star.as_deref()))
            .collect();
        for (top, import) in self.stars.get(&module).into_iter().flatten() {
            if !units.iter().any(|&(unit, _)| unit == *top) {
                units.push((*top, Some(import.as_str())));
            }
        }
        // Units in program order, so reports do not depend on hashing.
        units.sort_unstable();
        units
    }

    /// Every unit that may bind a global of `module`, with the name, or
    /// `None` and the code through which it may bind any name.
    pub(super) fn module(&self, module: usize) -> Vec<(Option<String>, usize, Option<&str>)> {
        let known = self.units.iter().filter(|((owner, _), _)| *owner == module);
        let mut units: Vec<_> = known
            .flat_map(|((_, name), units)| {
                units
                    .iter()
                    .map(|(unit, star)| (Some(name.clone()), *unit, star.as_deref()))
            })
            .collect();
        for (unit, code) in self.stars.get(&module).into_iter().flatten() {
            units.push((None, *unit, Some(code.as_str())));
        }
        units.sort_unstable();
        units
    }

    fn add_star(&mut self, module: usize, star: (usize, String)) -> bool {
        let stars = self.stars.entry(module).or_default();
        let new = !stars.contains(&star);
        if new {
            stars.push(star);
        }
        new
    }

    // A unit known to bind the name replaces the same unit through a `*`
    // import.
    fn add(&mut self, module: usize, name: &str, unit: usize, star: Option<&str>) -> bool {
        let units = self.units.entry((module, name.to_owned())).or_default();
        match units.iter_mut().find(|(owner, _)| *owner == unit) {
            Some((_, found)) if found.is_some() && star.is_none() => {
                *found = None;
                true
            }
            Some(_) => false,
            None => {
                units.push((unit, star.map(str::to_owned)));
                true
            }
        }
    }
}

/// A global that a unit binds, where the unit's code binds it.
pub(super) struct Binding {
    pub(super) unit: usize,
    pub(super) module: usize,
    pub(super) name: String,
    /// The target as the code spells it.
    pub(super) spelling: String,
    pub(super) range: TextRange,
}

impl Binding {
    fn new(unit: usize, module: usize, name: &str, spelling: &str, range: TextRange) -> Self {
        Self {
            unit,
            module,
            name: name.to_owned(),
            spelling: spelling.to_owned(),
            range,
        }
    }
}

/// Find the globals each unit binds, and the units that may bind each
/// global. A unit binds the globals ty records a definition of in its code,
/// in the module scope or in a scope that declares them `global`, and the
/// globals it deletes. It binds `X` in a program module `m` when it stores
/// or deletes `m.X` or calls `setattr` or `delattr` on `m`, or any name of
/// `m` when the call computes it. `from m import X` also takes the owners
/// of `X` in `m`, and `from m import *` those of each name it binds.
pub(super) fn owners(program: &Program, layout: &Layout) -> (Owners, Vec<Binding>) {
    let mut finder = Finder {
        program,
        layout,
        owners: Owners::default(),
        bindings: Vec::new(),
        imports: Vec::new(),
        stars: Vec::new(),
    };
    for (index, module) in program.modules.iter().enumerate() {
        finder.definitions(index);
        for (unit, piece) in layout.pieces(index, module.parsed.suite()) {
            finder.statement(index, unit, piece);
        }
    }
    for binding in &finder.bindings {
        let owners = &mut finder.owners;
        owners.add(binding.module, &binding.name, binding.unit, None);
    }
    finder.follow_imports();
    (finder.owners, finder.bindings)
}

struct Finder<'p, 'db> {
    program: &'p Program<'db>,
    layout: &'p Layout,
    owners: Owners,
    bindings: Vec<Binding>,
    /// Each name a `from` import of a program module binds: the importer,
    /// the name, the source and the name in the source.
    imports: Vec<(usize, String, usize, String)>,
    /// Each `*` import of a program module without a literal `__all__`:
    /// the importer and the source.
    stars: Vec<(usize, usize)>,
}

impl Finder<'_, '_> {
    // Record the globals ty's definitions in a module bind.
    fn definitions(&mut self, index: usize) {
        let (program, layout) = (self.program, self.layout);
        let module = &program.modules[index];
        let parsed = &module.parsed;
        let db: &dyn ty_python_core::Db = module.model.db();
        let semantic = ty_python_core::semantic_index(db, module.model.program_file());
        for scope in semantic.scope_ids() {
            let scope = scope.file_scope_id(db);
            for (_, definition, _) in semantic.use_def_map(db, scope).definitions_with_usage() {
                let ScopedPlaceId::Symbol(symbol) = definition.place(db) else {
                    continue;
                };
                let name = semantic.place_table(scope).symbol(symbol).name().as_str();
                if !binds_global(semantic, scope, name) {
                    continue;
                }
                let kind = definition.kind(db);
                // Loop headers and nested bindings merge bindings that have their own.
                if !kind.is_user_visible() {
                    continue;
                }
                let range = kind.target_range(parsed);
                if module.dead.contains(range) {
                    continue;
                }
                let unit = layout.unit(program, index, range);
                match kind {
                    // A top-level function owns its name for its readers,
                    // but the top level runs its `def`.
                    DefinitionKind::Function(_)
                        if layout.functions.contains_key(&(index, range.start())) =>
                    {
                        self.owners.add(index, name, unit, None);
                        continue;
                    }
                    // ty binds each name a program module's `*` import
                    // takes. Reads of them reference the source's owners,
                    // so the import itself does not write them.
                    DefinitionKind::StarImport(import) => {
                        if let Some(source) = program.source_index(index, import.import(parsed)) {
                            self.owners.add(index, name, unit, None);
                            let found = (index, name.to_owned(), source, name.to_owned());
                            self.imports.push(found);
                        }
                        continue;
                    }
                    DefinitionKind::ImportFrom(import) => {
                        if let Some(source) = program.source_index(index, import.import(parsed)) {
                            let original = import.alias(parsed).name.to_string();
                            self.imports
                                .push((index, name.to_owned(), source, original));
                        }
                    }
                    _ => {}
                }
                self.bindings
                    .push(Binding::new(unit, index, name, name, range));
            }
        }
    }

    // Record the `*` imports in a piece of the top level at any depth, and the
    // bindings ty has no definition for: deletions, module attributes and `setattr`.
    fn statement(&mut self, index: usize, unit: usize, piece: Piece) {
        let program = self.program;
        let Module { model, dead, .. } = &program.modules[index];
        if dead.contains(piece.stmt().range()) {
            return;
        }
        let db: &dyn ty_python_core::Db = model.db();
        let semantic = ty_python_core::semantic_index(db, model.program_file());
        let mut stores = Stores {
            dead,
            stars: Vec::new(),
            deleted: Vec::new(),
            attributes: Vec::new(),
            calls: Vec::new(),
        };
        piece.visit(&mut stores);
        for import in stores.stars {
            if let Some(source) = program.source_index(index, import) {
                // With a literal `__all__`, the import takes only the listed
                // names, which ty records definitions of.
                let file = program.modules[source].model.program_file();
                if static_dunder_all::static_dunder_all(db, file).is_none() {
                    self.stars.push((index, source));
                }
            } else {
                let star = (unit, spelling(program, index, import));
                self.owners.add_star(index, star);
            }
        }
        for name in stores.deleted {
            let scope = semantic
                .try_expression_scope_id(&ExprRef::Name(name))
                .unwrap_or(FileScopeId::global());
            if binds_global(semantic, scope, &name.id) {
                let binding = Binding::new(unit, index, &name.id, &name.id, name.range);
                self.bindings.push(binding);
            }
        }
        for (expr, attribute) in stores.attributes {
            for target in modules_of(program, index, &attribute.value) {
                let spelling = written(program, index, expr);
                let binding = Binding::new(unit, target, &attribute.attr, &spelling, expr.range());
                self.bindings.push(binding);
            }
        }
        for call in stores.calls {
            let Some((targets, name)) = setattr(program, index, call) else {
                continue;
            };
            for target in targets {
                if let Some(name) = name {
                    let object = written(program, index, &call.arguments.args[0]);
                    let spelling = attribute(&object, name);
                    let binding = Binding::new(unit, target, name, &spelling, call.range());
                    self.bindings.push(binding);
                } else {
                    let star = (unit, spelling(program, index, call));
                    self.owners.add_star(target, star);
                }
            }
        }
    }

    // Give each name an import binds the owners of the name it imports,
    // and each `*` import the stars of its source, until none change.
    fn follow_imports(&mut self) {
        let owners = &mut self.owners;
        let mut changed = true;
        while changed {
            changed = false;
            for &(module, source) in &self.stars {
                for star in owners.stars.get(&source).cloned().unwrap_or_default() {
                    changed |= owners.add_star(module, star);
                }
            }
            for (module, name, source, original) in &self.imports {
                let found: Vec<_> = owners
                    .get(*source, original)
                    .into_iter()
                    .map(|(unit, star)| (unit, star.map(str::to_owned)))
                    .collect();
                for (unit, star) in found {
                    changed |= owners.add(*module, name, unit, star.as_deref());
                }
            }
        }
    }
}

fn binds_global(semantic: &SemanticIndex, scope: FileScopeId, name: &str) -> bool {
    scope.is_global()
        || semantic
            .place_table(scope)
            .symbol_by_name(name)
            .is_some_and(Symbol::is_global)
}

// The `*` imports in a statement, the names it deletes, the attributes it
// stores or deletes, and the calls that may be to `setattr` or `delattr`, at
// any depth. Python allows `*` imports only at module level.
struct Stores<'a, 'd> {
    dead: &'d Dead,
    stars: Vec<&'a StmtImportFrom>,
    deleted: Vec<&'a ExprName>,
    attributes: Vec<(&'a Expr, &'a ExprAttribute)>,
    calls: Vec<&'a ExprCall>,
}

impl<'a> Visitor<'a> for Stores<'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if self.dead.contains(stmt.range()) {
            return;
        }
        if let Stmt::ImportFrom(import) = stmt
            && import.names.iter().any(|alias| alias.name.as_str() == "*")
        {
            self.stars.push(import);
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) if name.ctx == ExprContext::Del => self.deleted.push(name),
            Expr::Attribute(attribute)
                if matches!(attribute.ctx, ExprContext::Store | ExprContext::Del) =>
            {
                self.attributes.push((expr, attribute));
            }
            // Only ty can tell which calls are to `setattr` or `delattr`.
            Expr::Call(call) if call.arguments.args.len() >= 2 => self.calls.push(call),
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

// The program modules that `expr` may evaluate to. ty types an expression that
// it proves unreachable as `Never`, but the interpreter may run it, so there
// the modules come from the imports that bind the name.
fn modules_of(program: &Program, module: usize, expr: &Expr) -> BTreeSet<usize> {
    let Module { model, parsed, .. } = &program.modules[module];
    if !analysis::unreachable(model, expr.range()) {
        return program.module_of(module, expr).into_iter().collect();
    }
    let db = model.db();
    let resolve = |name: &str| program.module_index(model.resolve_module(Some(name), 0)?.file(db)?);
    match expr {
        Expr::Name(name) => analysis::definitions_named(model, &name.id)
            .into_iter()
            .filter_map(|definition| match definition.kind(db) {
                DefinitionKind::Import(import) => {
                    let alias = import.alias(parsed);
                    // `import a.b` binds `a`.
                    resolve(alias.asname.as_ref().map_or(&name.id, |_| &alias.name.id))
                }
                DefinitionKind::ImportFrom(from) => {
                    let import = from.import(parsed);
                    let source = model.resolve_module(import.module.as_deref(), import.level)?;
                    let name = &from.alias(parsed).name;
                    resolve(&format!("{}.{name}", source.name(db)))
                }
                _ => None,
            })
            .collect(),
        Expr::Attribute(attribute) => modules_of(program, module, &attribute.value)
            .into_iter()
            .filter_map(|package| {
                let package = &program.modules[package].name;
                resolve(&format!("{package}.{}", attribute.attr))
            })
            .collect(),
        _ => BTreeSet::new(),
    }
}

/// The program modules whose attribute a call to the builtin `setattr` or
/// `delattr` may bind, and the attribute's name when the call spells it as a
/// literal.
pub(super) fn setattr<'a>(
    program: &Program,
    module: usize,
    call: &'a ExprCall,
) -> Option<(BTreeSet<usize>, Option<&'a str>)> {
    let [object, name, ..] = &*call.arguments.args else {
        return None;
    };
    let model = &program.modules[module].model;
    let db = model.db();
    let builtin = if analysis::unreachable(model, call.range()) {
        call.func.as_name_expr().is_some_and(|name| {
            matches!(name.id.as_str(), "setattr" | "delattr")
                && analysis::definitions_named(model, &name.id).is_empty()
        })
    } else {
        let ty @ Type::FunctionLiteral(_) = call.func.inferred_type(model)? else {
            return None;
        };
        let definition = ty
            .definition(db, &model.program_environment())?
            .definition()?;
        let builtins = model.resolve_module(Some("builtins"), 0)?.file(db)?;
        let function = definition.name(db);
        definition.file(db) == builtins
            && matches!(function.as_deref(), Some("setattr" | "delattr"))
    };
    if !builtin {
        return None;
    }
    let name = match name {
        Expr::StringLiteral(string) => Some(string.value.to_str()),
        _ => None,
    };
    Some((modules_of(program, module, object), name))
}

/// How the code spells a name or attribute, on one line even when the
/// source splits it.
pub(super) fn written(program: &Program, module: usize, expr: &Expr) -> String {
    match expr {
        Expr::Name(name) => name.id.to_string(),
        Expr::Attribute(attribute) => {
            format!(
                "{}.{}",
                written(program, module, &attribute.value),
                attribute.attr
            )
        }
        _ => spelling(program, module, expr),
    }
}

/// How a note spells attribute `name` of `object`, escaping a name that
/// `setattr` spells with characters such as line feeds.
pub(super) fn attribute(object: &str, name: &str) -> String {
    format!("{object}.{}", name.escape_debug())
}

/// An expression's source text, on one line.
pub(super) fn spelling(program: &Program, module: usize, expr: &impl Ranged) -> String {
    let model = &program.modules[module].model;
    let text = source::source_text(model.db(), model.file());
    let text = &text[expr.range()];
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
