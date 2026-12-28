//! Variables that functions rebind through `global` and `nonlocal`.

use std::collections::{HashMap, HashSet};

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    Expr, ExprName, Stmt, StmtFunctionDef, StmtGlobal, StmtNonlocal,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{
    FileScopeId, SemanticIndex, definition::DefinitionKind, place::ScopedPlaceId, scope::ScopeKind,
    semantic_index,
};
use ty_python_semantic::SemanticModel;

use super::unreachable;

/// A variable: the scope that holds it and its name.
pub(crate) type Variable = (FileScopeId, String);

/// The variables that a function rebinds from outside their scope, with the
/// target of each of their bindings in every scope.
pub(crate) struct Rebound {
    bindings: HashMap<Variable, Vec<TextRange>>,
    // Those that a function deletes.
    deleted: HashSet<Variable>,
}

impl Rebound {
    pub(crate) fn new(model: &SemanticModel, parsed: &ParsedModuleRef) -> Self {
        let db: &dyn ty_python_core::Db = model.db();
        let index = semantic_index(db, model.program_file());
        let scopes = || index.scope_ids().map(|scope| scope.file_scope_id(db));
        let mut variables: HashMap<Variable, Vec<TextRange>> = scopes()
            .flat_map(|scope| {
                index
                    .place_table(scope)
                    .symbols()
                    .filter(|symbol| symbol.is_bound() && symbol.has_scope_declaration())
                    .filter_map(move |symbol| {
                        let holder = holder(index, scope, symbol.name())?;
                        (holder != scope).then(|| ((holder, symbol.name().to_string()), Vec::new()))
                    })
            })
            .collect();
        if variables.is_empty() {
            return Self {
                bindings: variables,
                deleted: HashSet::new(),
            };
        }
        for scope in scopes() {
            for (_, definition, _) in index.use_def_map(db, scope).definitions_with_usage() {
                let ScopedPlaceId::Symbol(symbol) = definition.place(db) else {
                    continue;
                };
                let kind = definition.kind(db);
                if !kind.category(false, parsed).is_binding()
                    || matches!(
                        kind,
                        DefinitionKind::LoopHeader(_) | DefinitionKind::NestedBindings(_)
                    )
                {
                    continue;
                }
                let name = index.place_table(scope).symbol(symbol).name();
                if let Some(holder) = holder(index, scope, name)
                    && let Some(bindings) = variables.get_mut(&(holder, name.to_string()))
                {
                    bindings.push(kind.target_range(parsed));
                }
            }
        }
        let deleted = deleted(model, parsed.suite());
        Self {
            bindings: variables,
            deleted,
        }
    }

    /// The variables, with the targets of their bindings, in source order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&Variable, &[TextRange])> {
        let mut variables: Vec<_> = self
            .bindings
            .iter()
            .map(|(variable, bindings)| (variable, bindings.as_slice()))
            .collect();
        variables.sort_by_key(|&((scope, name), bindings)| {
            (bindings.first().map(Ranged::start), *scope, name)
        });
        variables.into_iter()
    }

    /// The names of the module-level variables.
    pub(crate) fn globals(&self) -> impl Iterator<Item = &str> {
        self.bindings
            .keys()
            .filter(|(scope, _)| scope.is_global())
            .map(|(_, name)| name.as_str())
    }

    /// The targets of the bindings of the module-level variable `name`, if a
    /// function rebinds it.
    pub(crate) fn global(&self, name: &str) -> Option<&[TextRange]> {
        let variable = (FileScopeId::global(), name.to_owned());
        self.bindings.get(&variable).map(Vec::as_slice)
    }

    /// The variable that `name` reads or binds, if a function rebinds it,
    /// with its bindings.
    pub(crate) fn find(
        &self,
        model: &SemanticModel,
        name: &ExprName,
    ) -> Option<(Variable, &[TextRange])> {
        if self.bindings.is_empty() {
            return None;
        }
        let variable = (variable_scope(model, name)?, name.id.to_string());
        let bindings = self.bindings.get(&variable)?;
        Some((variable, bindings))
    }

    /// Report whether a function from inside the scope of the variable that
    /// `name` reads or deletes can delete it.
    pub(crate) fn can_be_deleted(&self, model: &SemanticModel, name: &ExprName) -> bool {
        !self.deleted.is_empty()
            && variable_scope(model, name)
                .is_some_and(|scope| self.deleted.contains(&(scope, name.id.to_string())))
    }
}

/// Report whether `name` is a variable of a function around the one that uses
/// it.
pub(crate) fn is_nonlocal(model: &SemanticModel, name: &ExprName) -> bool {
    variable_scope(model, name)
        .is_some_and(|holder| !holder.is_global() && Some(holder) != model.scope(name.into()))
}

// The variables that a `del` outside their scope deletes.
fn deleted(model: &SemanticModel, suite: &[Stmt]) -> HashSet<Variable> {
    struct Deletions<'m, 'db> {
        model: &'m SemanticModel<'db>,
        found: HashSet<Variable>,
    }
    impl<'a> Visitor<'a> for Deletions<'_, '_> {
        fn visit_expr(&mut self, expr: &'a Expr) {
            if let Expr::Name(name) = expr
                && name.ctx.is_del()
                && let Some(holder) = variable_scope(self.model, name)
                && Some(holder) != self.model.scope(name.into())
            {
                self.found.insert((holder, name.id.to_string()));
            }
            visitor::walk_expr(self, expr);
        }
    }
    let mut deletions = Deletions {
        model,
        found: HashSet::new(),
    };
    deletions.visit_body(suite);
    deletions.found
}

// The scope that holds the variable `name` reads or binds, or `None` for a
// builtin.
fn variable_scope(model: &SemanticModel, name: &ExprName) -> Option<FileScopeId> {
    let index = semantic_index(model.db(), model.program_file());
    holder(index, model.scope(name.into())?, &name.id)
}

// The scope that holds the variable called `name` in `scope`.
fn holder(index: &SemanticIndex, scope: FileScopeId, name: &str) -> Option<FileScopeId> {
    index
        .ancestor_scopes(scope)
        .filter(|&(id, outer)| id == scope || outer.kind() != ScopeKind::Class)
        .find_map(|(id, _)| {
            let symbol = index.place_table(id).symbol_by_name(name)?;
            if symbol.is_global() {
                Some(FileScopeId::global())
            } else {
                (symbol.is_bound() && !symbol.is_nonlocal()).then_some(id)
            }
        })
}

/// The names that `def` declares `global`, outside the functions in it.
pub(crate) fn declared_globals(def: &StmtFunctionDef) -> HashSet<String> {
    struct Globals(HashSet<String>);
    impl<'a> Visitor<'a> for Globals {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::Global(global) => self.0.extend(global.names.iter().map(ToString::to_string)),
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                _ => visitor::walk_stmt(self, stmt),
            }
        }
        fn visit_expr(&mut self, _: &'a Expr) {}
    }
    let mut globals = Globals(HashSet::new());
    globals.visit_body(&def.body);
    globals.0
}

/// The places that declare `name` `global` or `nonlocal` in `suite`.
pub(crate) fn declarations(suite: &[Stmt], name: &str) -> Vec<TextRange> {
    struct Declarations<'n>(&'n str, Vec<TextRange>);
    impl<'a> Visitor<'a> for Declarations<'_> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if let Stmt::Global(StmtGlobal { names, .. })
            | Stmt::Nonlocal(StmtNonlocal { names, .. }) = stmt
            {
                let found = names.iter().filter(|found| found.as_str() == self.0);
                self.1.extend(found.map(Ranged::range));
            } else {
                visitor::walk_stmt(self, stmt);
            }
        }
        fn visit_expr(&mut self, _: &'a Expr) {}
    }
    let mut declarations = Declarations(name, Vec::new());
    declarations.visit_body(suite);
    declarations.1
}

/// The reads in `suite` of variables that a function rebinds.
pub(crate) fn reads<'a>(
    model: &SemanticModel,
    suite: &'a [Stmt],
    rebound: &Rebound,
) -> Vec<&'a ExprName> {
    struct Reads<'m, 'db, 'a> {
        model: &'m SemanticModel<'db>,
        names: Vec<&'a ExprName>,
    }
    impl<'a> Visitor<'a> for Reads<'_, '_, 'a> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if unreachable(self.model, stmt.range()) {
                return;
            }
            if let Stmt::AugAssign(assign) = stmt
                && let Expr::Name(name) = assign.target.as_ref()
            {
                self.names.push(name);
            }
            visitor::walk_stmt(self, stmt);
        }
        fn visit_expr(&mut self, expr: &'a Expr) {
            if unreachable(self.model, expr.range()) {
                return;
            }
            if let Expr::Name(name) = expr
                && name.ctx.is_load()
            {
                self.names.push(name);
            }
            visitor::walk_expr(self, expr);
        }
    }
    if rebound.bindings.is_empty() {
        return Vec::new();
    }
    let mut reads = Reads {
        model,
        names: Vec::new(),
    };
    reads.visit_body(suite);
    reads
        .names
        .retain(|name| rebound.find(model, name).is_some());
    reads.names
}
