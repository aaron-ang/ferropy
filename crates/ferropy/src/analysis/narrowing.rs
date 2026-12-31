//! Work around gaps in how ty narrows a type variable.

use ruff_python_ast::{
    Expr, ExprSubscript, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_core::{definition::Definition, place::PlaceExpr};
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type},
};

use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Base, Classes},
        exceptions,
    },
    rust_type::{self, ClassTable},
    syntax::Unsupported,
};

/// Name the test that `value` is an instance of a class in `tested` that ty
/// can wrongly prove false. `enclosing` is the class whose body holds the test.
///
/// Once code excludes a class or a literal from a type variable, ty also takes
/// the variable for no instance of a superclass: after `isinstance(x, bool)`
/// fails, it finds what `isinstance(x, int)` guards unreachable. It does so only
/// for some forms of the test, but this rejects them all, except for a nested
/// tuple of classes or one that a variable holds, which ty always gets right.
///
/// TODO: Delete this function once ty narrows such a variable
/// (<https://github.com/astral-sh/ty/issues/5413>).
pub(crate) fn unproven<'db>(
    model: &SemanticModel<'db>,
    classes: &Classes<'_, 'db>,
    program: &ClassTable,
    enclosing: Option<usize>,
    value: &Expr,
    tested: &[Expr],
) -> Option<Unsupported> {
    let db = model.db();
    let environment = model.program_environment();
    let excludes = |ty: Type<'db>| {
        if !rust_type::is_type_variable(db, ty) && !rust_type::is_self(db, ty) {
            return false;
        }
        // ty exports only the positive elements of an intersection.
        let text = ty.display(db, &environment).to_string();
        text.split(" & ")
            .filter_map(|element| element.strip_prefix('~'))
            .any(|excluded| {
                excluded.starts_with("Literal[")
                    || tested.iter().any(|class| {
                        can_derive(model, classes, program, enclosing, name(excluded), class)
                    })
            })
    };
    let gap = match value.inferred_type(model)? {
        Type::Union(union) => union.elements(db).iter().copied().any(excludes),
        ty => excludes(ty),
    };
    let construct = "`isinstance` test of a type variable or `Self` after a test that excludes a \
                     subclass or a literal";
    gap.then(|| Unsupported::new(construct, false))
}

// The name of the class whose instances have the type that ty shows as `ty`,
// without its module and type arguments.
fn name(ty: &str) -> &str {
    let ty = ty.strip_prefix("Top[").unwrap_or(ty);
    let class = ty.split('[').next().unwrap_or(ty);
    class.rsplit('.').next().unwrap_or(class)
}

// Report whether a class called `name` can derive from the class that `base`
// names. Classes of the same name are not told apart. ty narrows correctly by a
// class that a variable holds.
fn can_derive<'db>(
    model: &SemanticModel<'db>,
    classes: &Classes<'_, 'db>,
    program: &ClassTable,
    enclosing: Option<usize>,
    name: &str,
    base: &Expr,
) -> bool {
    let Some(ty @ (Type::ClassLiteral(_) | Type::GenericAlias(_))) = base.inferred_type(model)
    else {
        return false;
    };
    let called = |class: usize| classes.entries[class].statement.name == *name;
    if let Some((base, _)) = classes.exact(model, ty, enclosing) {
        return program
            .family(base)
            .any(|class| class != base && called(class));
    }
    // ty finds every value to be an `object`.
    if analysis::builtin(model, base, "object") {
        return false;
    }
    let exception = exceptions::line(model, ty).map(|line| line[0]);
    let inherits = |class: usize| {
        classes.resolution_order(class).is_none_or(|order| {
            order.iter().any(|&base| match base {
                Base::Class(_) => false,
                Base::Exception(name) => {
                    exception.is_some_and(|base| exceptions::derives(model, name, base))
                }
                Base::External(_) | Base::Unknown => true,
            })
        })
    };
    if (0..classes.entries.len()).any(|class| called(class) && inherits(class)) {
        return true;
    }
    match exception {
        Some(base) => exceptions::derives(model, name, base),
        None => name == "bool" && is_int(model, ty),
    }
}

// Report whether `ty` is the built-in class `int`, under any name.
fn is_int<'db>(model: &SemanticModel<'db>, ty: Type<'db>) -> bool {
    let (db, environment) = (model.db(), model.program_environment());
    let definition = |ty: Type<'db>| ty.definition(db, &environment)?.definition();
    let int = KnownClass::Int.to_instance(db, &environment);
    definition(ty).is_some_and(|class| Some(class) == definition(int))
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
