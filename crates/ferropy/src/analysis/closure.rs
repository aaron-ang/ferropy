//! Names a nested function reads from the functions that enclose it.

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    Expr, ExprName, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{definition::DefinitionKind, place::ScopedPlaceId, semantic_index};
use ty_python_semantic::SemanticModel;

/// A name that a nested function reads from a function around it.
pub(crate) struct Free<'a> {
    /// The first read of the name in the nested function.
    pub(crate) name: &'a ExprName,
    /// The range of the enclosing function that binds the name.
    pub(crate) binder: TextRange,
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
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let mut free: Vec<Free> = Vec::new();
    for name in loads.0 {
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
        if scope.is_global() || def.range().contains_range(target) {
            continue;
        }
        let place = definition.place(db);
        let ScopedPlaceId::Symbol(_) = place else {
            continue;
        };
        let Some(binder) = index.scope(scope).node().as_function() else {
            continue;
        };
        let binder = binder.node(parsed).range();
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
