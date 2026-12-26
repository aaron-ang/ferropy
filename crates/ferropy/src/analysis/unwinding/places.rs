//! Index the variables of a scope.

use std::collections::HashMap;

use ruff_python_ast::{
    Alias, ExceptHandler, Expr, Stmt,
    comparable::ComparableExpr,
    helpers,
    visitor::{self, Visitor},
};
use ty_python_semantic::{HasType, SemanticModel, types::Type};

use super::state::{Held, State, Value};

/// The variables of a scope, and the items with constant keys, which ty tracks
/// like variables.
pub(super) struct Places<'a, 'db> {
    pub(super) model: &'a SemanticModel<'db>,
    pub(super) indexes: HashMap<String, usize>,
    pub(super) uses: Vec<Uses<'db>>,
    pub(super) tries: bool,
}

#[derive(Default)]
pub(super) struct Uses<'db> {
    pub(super) item: bool,
    pub(super) stored: bool,
    pub(super) loads: Vec<Type<'db>>,
}

impl<'a, 'db> Places<'a, 'db> {
    pub(super) fn new(model: &'a SemanticModel<'db>) -> Self {
        Self {
            model,
            indexes: HashMap::new(),
            uses: Vec::new(),
            tries: false,
        }
    }

    fn add(&mut self, place: String) -> &mut Uses<'db> {
        let item = place.contains('[');
        let index = *self.indexes.entry(place).or_insert_with(|| {
            self.uses.push(Uses {
                item,
                ..Uses::default()
            });
            self.uses.len() - 1
        });
        &mut self.uses[index]
    }

    pub(super) fn store(&mut self, place: String) {
        self.add(place).stored = true;
    }

    // What the scope finds in its variables. One that it assigns is unbound.
    pub(super) fn initial(&self) -> State<'db> {
        self.uses
            .iter()
            .map(|uses| Value {
                known: if uses.stored && !uses.item {
                    Vec::new()
                } else {
                    vec![Held::Initial]
                },
                ignored: Vec::new(),
            })
            .collect()
    }
}

impl<'a> Visitor<'a> for Places<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        self.tries |= stmt.is_try_stmt();
        if let Stmt::FunctionDef(function) = stmt {
            self.store(function.name.to_string());
        }
        if let Stmt::AugAssign(assign) = stmt
            && let Some(place) = place(&assign.target)
        {
            self.store(place);
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Some(place) = place(expr) {
            let stores = match expr {
                Expr::Name(name) => name.ctx.is_store(),
                Expr::Subscript(subscript) => subscript.ctx.is_store(),
                _ => false,
            };
            let ty = expr.inferred_type(self.model);
            let uses = self.add(place);
            if stores {
                uses.stored = true;
            } else if let Some(ty) = ty
                && !matches!(ty, Type::Never)
                && !uses.loads.contains(&ty)
            {
                uses.loads.push(ty);
            }
        }
        visitor::walk_expr(self, expr);
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        if let Some(name) = &clause.name {
            self.store(name.to_string());
        }
        visitor::walk_except_handler(self, handler);
    }

    fn visit_alias(&mut self, alias: &'a Alias) {
        self.store(imported(alias).to_owned());
    }

    fn visit_annotation(&mut self, _: &'a Expr) {}
}

/// The name or the item with a constant key that ty narrows as one variable.
pub(super) fn place(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.to_string()),
        Expr::Subscript(subscript) if helpers::is_constant(&subscript.slice) => {
            let key = ComparableExpr::from(&*subscript.slice);
            Some(format!("{}[{key:?}]", place(&subscript.value)?))
        }
        _ => None,
    }
}

pub(super) fn imported(alias: &Alias) -> &str {
    let name = alias.asname.as_ref().unwrap_or(&alias.name);
    name.split('.').next().unwrap_or_default()
}
