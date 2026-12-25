//! Names a nested function or a generator expression reads from the scopes
//! that enclose it.

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    Expr, ExprContext, ExprGenerator, ExprName, Parameters, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_core::{definition::DefinitionKind, place::ScopedPlaceId, semantic_index};
use ty_python_semantic::SemanticModel;

/// A name that a nested function reads from a function around it.
pub(crate) struct Free<'a> {
    /// The first read of the name in the nested function.
    pub(crate) name: &'a ExprName,
    /// The range of the enclosing function that binds the name, or `None`
    /// for the module.
    pub(crate) binder: Option<TextRange>,
    /// The targets of every binding of the name in that function.
    pub(crate) bindings: Vec<TextRange>,
}

/// The names `def` and the functions nested in it read from the functions
/// around it, in the order it first reads them.
pub(crate) fn free_names<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    def: &'a StmtFunctionDef,
) -> Vec<Free<'a>> {
    let mut loads = Loads(Vec::new());
    loads.visit_body(&def.body);
    reads(model, parsed, def.range(), loads.0, false)
}

/// The names a generator expression reads after it evaluates its first
/// iterable, from the functions around it, or also from the module when
/// `module` is set, in the order it first reads them.
pub(crate) fn generator_free_names<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    generator: &'a ExprGenerator,
    module: bool,
) -> Vec<Free<'a>> {
    let mut loads = Loads(Vec::new());
    lazy_loads(generator, &mut loads);
    reads(model, parsed, generator.range(), loads.0, module)
}

// Collect the reads that run after `generator` evaluates its first iterable,
// including the lazy parts of generators inside that iterable.
fn lazy_loads<'a>(generator: &'a ExprGenerator, loads: &mut Loads<'a>) {
    for (index, clause) in generator.generators.iter().enumerate() {
        if index == 0 {
            Nested(loads).visit_expr(&clause.iter);
        } else {
            loads.visit_expr(&clause.iter);
        }
        for condition in &clause.ifs {
            loads.visit_expr(condition);
        }
    }
    loads.visit_expr(&generator.elt);
}

struct Nested<'l, 'a>(&'l mut Loads<'a>);

impl<'a> Visitor<'a> for Nested<'_, 'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Generator(generator) = expr {
            lazy_loads(generator, self.0);
        } else {
            visitor::walk_expr(self, expr);
        }
    }
}

// The reads among `loads` of names that a scope outside `inner` binds.
fn reads<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    inner: TextRange,
    loads: Vec<&'a ExprName>,
    module: bool,
) -> Vec<Free<'a>> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let mut free: Vec<Free> = Vec::new();
    for name in loads {
        if free.iter().any(|found| found.name.id == name.id)
            || super::unreachable(model, name.range())
        {
            continue;
        }
        let Some(reaching) = model.reaching_definitions(name) else {
            continue;
        };
        let Some(&definition) = reaching.definitions().first() else {
            continue;
        };
        let scope = definition.file_scope(db);
        let target = definition.kind(db).target_range(parsed);
        if (scope.is_global() && !module) || inner.contains_range(target) {
            continue;
        }
        let place = definition.place(db);
        let ScopedPlaceId::Symbol(_) = place else {
            continue;
        };
        let binder = if scope.is_global() {
            None
        } else if let Some(function) = index.scope(scope).node().as_function() {
            Some(function.node(parsed).range())
        } else {
            continue;
        };
        let bindings = index
            .use_def_map(db, scope)
            .definitions_with_usage()
            .filter(|(_, binding, _)| {
                let kind = binding.kind(db);
                binding.place(db) == place
                    && kind.category(false, parsed).is_binding()
                    && !matches!(
                        kind,
                        DefinitionKind::LoopHeader(_) | DefinitionKind::NestedBindings(_)
                    )
            })
            .map(|(_, binding, _)| binding.kind(db).target_range(parsed))
            .collect();
        free.push(Free {
            name,
            binder,
            bindings,
        });
    }
    free
}

struct Loads<'a>(Vec<&'a ExprName>);

impl<'a> Visitor<'a> for Loads<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && name.ctx.is_load()
        {
            self.0.push(name);
        }
        visitor::walk_expr(self, expr);
    }
}

/// The value of each binding in the scope that `target` binds the name of
/// `target` in, or `None` for a binding other than an assignment to the
/// name alone. Parameters are left out, since ty holds every binding to
/// their declared types.
pub(crate) fn binding_values<'ast>(
    model: &SemanticModel,
    parsed: &'ast ParsedModuleRef,
    target: &ExprName,
) -> Vec<Option<&'ast Expr>> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    for scope in index.scope_ids() {
        let scope = scope.file_scope_id(db);
        let definitions: Vec<_> = index
            .use_def_map(db, scope)
            .definitions_with_usage()
            .map(|(_, definition, _)| definition)
            .collect();
        let Some(place) = definitions
            .iter()
            .find(|definition| definition.kind(db).target_range(parsed) == target.range())
            .map(|definition| definition.place(db))
        else {
            continue;
        };
        return definitions
            .into_iter()
            .filter(|definition| {
                let kind = definition.kind(db);
                definition.place(db) == place
                    && kind.category(false, parsed).is_binding()
                    && !matches!(
                        kind,
                        DefinitionKind::LoopHeader(_)
                            | DefinitionKind::NestedBindings(_)
                            | DefinitionKind::Parameter(_)
                    )
            })
            .map(|definition| match definition.kind(db) {
                DefinitionKind::Assignment(assignment) if assignment.unpack().is_none() => {
                    Some(assignment.value(parsed))
                }
                DefinitionKind::AnnotatedAssignment(assignment) => assignment.value(parsed),
                _ => None,
            })
            .collect();
    }
    Vec::new()
}

/// Report whether a binding runs once, before `start`, on every path: it
/// binds a parameter, or a statement directly in `body` before `start` binds
/// it without a block around it.
pub(crate) fn runs_before(
    parameters: Option<&Parameters>,
    body: &[Stmt],
    start: TextSize,
    binding: TextRange,
) -> bool {
    parameters.is_some_and(|parameters| {
        parameters
            .iter()
            .any(|param| param.name().range() == binding)
    }) || body
        .iter()
        .take_while(|stmt| stmt.end() <= start)
        .any(|stmt| {
            matches!(
                stmt,
                Stmt::Assign(_)
                    | Stmt::AnnAssign(_)
                    | Stmt::FunctionDef(_)
                    | Stmt::Import(_)
                    | Stmt::ImportFrom(_)
            ) && stmt.range().contains_range(binding)
        })
}

/// Report whether a `del` statement in `body` deletes `name`, outside nested
/// scopes.
pub(crate) fn deletes(body: &[Stmt], name: &str) -> bool {
    struct Deletes<'n> {
        name: &'n str,
        found: bool,
    }

    impl<'a> Visitor<'a> for Deletes<'_> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                Stmt::Delete(delete) => {
                    for target in &delete.targets {
                        self.visit_expr(target);
                    }
                }
                _ => visitor::walk_stmt(self, stmt),
            }
        }

        fn visit_expr(&mut self, expr: &'a Expr) {
            match expr {
                Expr::Name(target) if target.ctx == ExprContext::Del => {
                    self.found |= target.id == self.name;
                }
                Expr::Lambda(_) => {}
                _ => visitor::walk_expr(self, expr),
            }
        }
    }

    let mut deletes = Deletes { name, found: false };
    deletes.visit_body(body);
    deletes.found
}
