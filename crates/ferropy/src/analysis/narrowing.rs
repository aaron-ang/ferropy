//! Work around gaps in how ty narrows a type variable.

use ruff_python_ast::{
    Expr, ExprSubscript, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_core::{definition::Definition, place::PlaceExpr};
use ty_python_semantic::{SemanticModel, types::Type};

use crate::{
    analysis::{self, aliases::InferredType},
    rust_type,
    syntax::Unsupported,
};

/// Name the test that `value` is an instance of a class in `classes` that ty
/// can wrongly prove false.
///
/// Once code excludes `bool` or a literal from a type variable, ty also takes
/// the variable for no instance of a superclass: after `isinstance(x, bool)`
/// fails, it finds what `isinstance(x, int)` guards unreachable.
pub(crate) fn unproven(
    model: &SemanticModel,
    value: &Expr,
    classes: &[&Expr],
) -> Option<Unsupported> {
    let db = model.db();
    let environment = model.program_environment();
    let integers = classes
        .iter()
        .any(|class| analysis::builtin(model, class, "int"));
    let excludes = |ty: Type| {
        // ty exports only the positive elements of an intersection.
        let text = ty.display(db, &environment).to_string();
        rust_type::is_type_variable(db, ty)
            && text
                .split(" & ")
                .any(|element| integers && element == "~bool" || element.starts_with("~Literal["))
    };
    let gap = match value.inferred_type(model)? {
        Type::Union(union) => union.elements(db).iter().copied().any(excludes),
        ty => excludes(ty),
    };
    let construct =
        "`isinstance` test of a type variable after a test that excludes `bool` or a literal";
    gap.then(|| Unsupported::new(construct, false))
}

/// The types that ty gives the reads of the item that `item` names, in the
/// outermost function around it and in the code of the module outside functions.
///
/// A test narrows only the reads of the item that follow it, so the type of the
/// item that the test itself reads is among them. There are none where ty never
/// narrows the item, as for a key that is not a literal.
pub(crate) fn item_types<'db>(
    model: &SemanticModel<'db>,
    suite: &[Stmt],
    item: &ExprSubscript,
) -> Vec<Type<'db>> {
    let Some(place) = PlaceExpr::try_from_expr(item) else {
        return Vec::new();
    };
    let mut reads = Reads {
        model,
        item,
        place,
        bindings: bindings(model, &item.value),
        types: Vec::new(),
    };
    reads.visit_body(suite);
    reads.types
}

struct Reads<'e, 'm, 'db> {
    model: &'m SemanticModel<'db>,
    item: &'e ExprSubscript,
    place: PlaceExpr,
    bindings: Vec<Definition<'db>>,
    types: Vec<Type<'db>>,
}

impl Reads<'_, '_, '_> {
    // Another variable, or another binding of this one, can have the same name.
    fn same_binding(&self, read: &ExprSubscript) -> bool {
        let bindings = bindings(self.model, &read.value);
        bindings.is_empty()
            || self.bindings.is_empty()
            || bindings
                .iter()
                .any(|binding| self.bindings.contains(binding))
    }
}

impl<'e> Visitor<'e> for Reads<'e, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'e Stmt) {
        if !stmt.is_function_def_stmt() || stmt.range().contains_range(self.item.range()) {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'e Expr) {
        if let Expr::Subscript(read) = expr
            && read.ctx.is_load()
            && PlaceExpr::try_from_expr(read).as_ref() == Some(&self.place)
            && self.same_binding(read)
        {
            self.types.extend(read.inferred_type(self.model));
        }
        visitor::walk_expr(self, expr);
    }
}

// The bindings that the variable at the root of `expr` can have, or none where
// ty does not tell.
fn bindings<'db>(model: &SemanticModel<'db>, mut expr: &Expr) -> Vec<Definition<'db>> {
    let name = loop {
        expr = match expr {
            Expr::Name(name) => break name,
            Expr::Attribute(attr) => &attr.value,
            Expr::Subscript(sub) => &sub.value,
            Expr::Named(named) => &named.target,
            _ => return Vec::new(),
        };
    };
    model
        .reaching_definitions(name)
        .map_or_else(Vec::new, |reaching| reaching.definitions().to_vec())
}

#[cfg(test)]
mod tests;
