//! Find the code that `CPython` never runs.
//!
//! ty's reachability answers what a type checker sees, so it takes
//! `TYPE_CHECKING` as true, trusts annotations, and assumes that code without
//! an operation that can fail raises nothing, not even `KeyboardInterrupt`.
//! Here, code counts as dead only if its place in the source proves it, and
//! may run otherwise.

use std::cell::LazyCell;

use ruff_db::parsed;
use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprUnaryOp, Stmt, UnaryOp,
    helpers::{self, Truthiness},
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{SemanticModel, types::Type};

use crate::{
    analysis::{self, aliases::InferredType},
    program, third_party,
};

/// The code in a module that `CPython` never runs: what follows a `return`,
/// `raise`, `break` or `continue` in the same block, and the branches that a
/// constant test rules out.
pub(crate) struct Dead(Vec<TextRange>);

impl Dead {
    /// Find the dead code in a program module, whose `body` ty parsed. The
    /// constant tests are literals, `TYPE_CHECKING` where it can only be
    /// false, and checks of the release and platform that `body` leaves
    /// unchanged.
    pub(crate) fn in_module(model: &SemanticModel, body: &[Stmt]) -> Self {
        let changed = LazyCell::new(|| changed(model, body));
        Self::find(body, &|test| {
            if type_checking(model, test) {
                Some(false)
            } else {
                environment(model, test, &changed)
            }
        })
    }

    /// Find the dead code in an installed module, whose `body` ty need not
    /// have parsed.
    pub(crate) fn in_installed(model: &SemanticModel, body: &[Stmt]) -> Self {
        Self::find(body, &|test| type_checking(model, test).then_some(false))
    }

    /// Find the dead code in a doctest example. Its names come from the
    /// module's namespace as the example runs, so only literals are constant.
    pub(crate) fn in_example(body: &[Stmt]) -> Self {
        Self::find(body, &|_| None)
    }

    fn find(body: &[Stmt], constant: &dyn Fn(&Expr) -> Option<bool>) -> Self {
        let mut finder = Finder {
            constant,
            found: Vec::new(),
        };
        finder.visit_body(body);
        Self(finder.found)
    }

    /// Report whether `CPython` never runs the code in `range`.
    pub(crate) fn contains(&self, range: TextRange) -> bool {
        // The ranges are disjoint and in source order.
        let after = self.0.partition_point(|dead| dead.start() <= range.start());
        after > 0 && self.0[after - 1].contains_range(range)
    }
}

struct Finder<'c> {
    constant: &'c dyn Fn(&Expr) -> Option<bool>,
    found: Vec<TextRange>,
}

impl Finder<'_> {
    fn truth(&self, test: &Expr) -> Option<bool> {
        if let Expr::UnaryOp(ExprUnaryOp {
            op: UnaryOp::Not,
            operand,
            ..
        }) = test
        {
            return self.truth(operand).map(|truth| !truth);
        }
        literal(test).or_else(|| (self.constant)(test))
    }

    fn branch(&mut self, body: &[Stmt], runs: bool) {
        if runs {
            self.visit_body(body);
        } else {
            self.dead(body);
        }
    }

    fn dead(&mut self, body: &[Stmt]) {
        if let [first, .., last] | [first @ last] = body {
            self.found.push(TextRange::new(first.start(), last.end()));
        }
    }
}

impl Visitor<'_> for Finder<'_> {
    fn visit_body(&mut self, body: &[Stmt]) {
        for (index, stmt) in body.iter().enumerate() {
            self.visit_stmt(stmt);
            if matches!(
                stmt,
                Stmt::Return(_) | Stmt::Raise(_) | Stmt::Break(_) | Stmt::Continue(_)
            ) {
                self.dead(&body[index + 1..]);
                break;
            }
        }
    }

    fn visit_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::If(block) => {
                let mut truth = self.truth(&block.test);
                self.branch(&block.body, truth != Some(false));
                let mut decided = truth == Some(true);
                for clause in &block.elif_else_clauses {
                    truth = clause.test.as_ref().and_then(|test| self.truth(test));
                    self.branch(&clause.body, !decided && truth != Some(false));
                    decided |= truth == Some(true);
                }
            }
            Stmt::While(block) => {
                let truth = self.truth(&block.test);
                self.branch(&block.body, truth != Some(false));
                self.branch(&block.orelse, truth != Some(true));
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    // Expressions hold no statements.
    fn visit_expr(&mut self, _: &Expr) {}
}

fn literal(expr: &Expr) -> Option<bool> {
    Truthiness::from_expr(expr, |_| false).into_bool()
}

// Whether `test` reads `TYPE_CHECKING` or `<module>.TYPE_CHECKING` and can
// only be false. The documentation promises that typing's constant is false
// at runtime, so writes to it through the module do not count.
fn type_checking(model: &SemanticModel, test: &Expr) -> bool {
    if !program::is_type_checking(test) {
        return false;
    }
    match test {
        Expr::Name(name) => bound_only(model, &name.id, |binding| match binding {
            Bound::From(module, name) => name == "TYPE_CHECKING" && typing(model, module),
            // Some other false literals, such as `[]`, can change in place.
            Bound::Value(value) => value
                .as_boolean_literal_expr()
                .is_some_and(|literal| !literal.value),
            Bound::Module(_) => false,
        }),
        Expr::Attribute(attribute) => match &*attribute.value {
            Expr::Name(name) => bound_only(
                model,
                &name.id,
                |binding| matches!(binding, Bound::Module(module) if typing(model, module)),
            ),
            _ => false,
        },
        _ => false,
    }
}

// Whether importing `module` runs typing's own code, not a file of the
// program with its name.
fn typing(model: &SemanticModel, module: &str) -> bool {
    matches!(module, "typing" | "typing_extensions") && !third_party::shadowed(model, module)
}

// The attributes of `sys` that describe the release and platform.
const ENVIRONMENT: [&str; 2] = ["version_info", "platform"];

// The attributes in `ENVIRONMENT` that the module may assign.
fn changed(model: &SemanticModel, body: &[Stmt]) -> Vec<&'static str> {
    struct Writes<'m, 'db> {
        model: &'m SemanticModel<'db>,
        found: Vec<&'static str>,
    }
    impl Writes<'_, '_> {
        // Adds the attributes that `name` may be, or all if it is computed.
        fn write(&mut self, object: &Expr, name: Option<&str>) {
            if names_sys(self.model, object) {
                let names = ENVIRONMENT.into_iter();
                self.found
                    .extend(names.filter(|&found| name.is_none_or(|name| name == found)));
            }
        }
    }
    impl Visitor<'_> for Writes<'_, '_> {
        fn visit_expr(&mut self, expr: &Expr) {
            match expr {
                Expr::Attribute(ExprAttribute {
                    value, attr, ctx, ..
                }) if ctx.is_store() => self.write(value, Some(attr)),
                Expr::Call(ExprCall {
                    func, arguments, ..
                }) if func.as_name_expr().is_some_and(|name| name.id == "setattr") => {
                    if let [object, name, ..] = &*arguments.args {
                        let name = name.as_string_literal_expr();
                        self.write(object, name.map(|name| name.value.to_str()));
                    }
                }
                _ => {}
            }
            visitor::walk_expr(self, expr);
        }
    }
    let mut writes = Writes {
        model,
        found: Vec::new(),
    };
    writes.visit_body(body);
    writes.found
}

// Whether `expr` may be the module `sys`. ty has no type for an expression it
// proves unreachable, so an import of `sys` under the same name counts too.
fn names_sys(model: &SemanticModel, expr: &Expr) -> bool {
    let db = model.db();
    if let Some(Type::ModuleLiteral(module)) = expr.inferred_type(model) {
        return module.module(db).name(db).as_str() == "sys";
    }
    let parsed = parsed::parsed_module(db, model.python_file()).load(db);
    expr.as_name_expr().is_some_and(|name| {
        analysis::definitions_named(model, &name.id)
            .into_iter()
            .any(|definition| match definition.kind(db) {
                DefinitionKind::Import(import) => import.alias(&parsed).name.as_str() == "sys",
                _ => false,
            })
    })
}

// The value of a test that depends on nothing but the release and platform
// the program is built for, as ty infers it. The module may assign the
// attributes in `changed`.
fn environment(model: &SemanticModel, test: &Expr, changed: &[&str]) -> Option<bool> {
    let constant = |name: &str| ENVIRONMENT.contains(&name) && !changed.contains(&name);
    let varies = helpers::any_over_expr(test, |expr| match expr {
        Expr::Name(name) => !bound_only(model, &name.id, |binding| match binding {
            Bound::Module(module) => module == "sys",
            Bound::From(module, name) => module == "sys" && constant(name),
            Bound::Value(_) => false,
        }),
        Expr::Attribute(attribute) => {
            !constant(&attribute.attr)
                && attribute.value.as_name_expr().is_some_and(|name| {
                    bound_only(model, &name.id, |binding| {
                        matches!(binding, Bound::Module(_))
                    })
                })
        }
        _ => false,
    });
    if varies {
        return None;
    }
    let ty = test.inferred_type(model)?;
    [true, false]
        .into_iter()
        .find(|&value| ty == Type::bool_literal(value))
}

// What a statement binds a name to.
enum Bound<'a> {
    // `import module`
    Module(&'a str),
    // `from module import name`
    From(&'a str, &'a str),
    Value(&'a Expr),
}

// Whether the module binds `name`, and every binding of it, in any scope and
// whether or not ty can reach it, satisfies `expected`.
fn bound_only(model: &SemanticModel, name: &str, expected: impl Fn(Bound) -> bool) -> bool {
    let db = model.db();
    let parsed = parsed::parsed_module(db, model.python_file()).load(db);
    let mut bound = false;
    for definition in analysis::definitions_named(model, name) {
        let binding = match definition.kind(db) {
            DefinitionKind::Import(import) => {
                let alias = import.alias(&parsed);
                // `import a.b` binds `a`.
                Bound::Module(if alias.asname.is_some() {
                    alias.name.as_str()
                } else {
                    name
                })
            }
            DefinitionKind::ImportFrom(from) => {
                let import = from.import(&parsed);
                let Some(module) = import.module.as_deref().filter(|_| import.level == 0) else {
                    return false;
                };
                Bound::From(module, from.alias(&parsed).name.as_str())
            }
            DefinitionKind::Assignment(assignment) => Bound::Value(assignment.value(&parsed)),
            DefinitionKind::AnnotatedAssignment(assignment) => {
                let Some(value) = assignment.value(&parsed) else {
                    continue;
                };
                Bound::Value(value)
            }
            _ => return false,
        };
        if !expected(binding) {
            return false;
        }
        bound = true;
    }
    // ty records the names that a `*` import binds only if it finds the module.
    bound
        && program::import_statements(parsed.suite(), program::Reach::Namespace)
            .into_iter()
            .filter_map(Stmt::as_import_from_stmt)
            .filter(|import| import.names.iter().any(|alias| &alias.name == "*"))
            .all(|import| {
                model
                    .resolve_module(import.module.as_deref(), import.level)
                    .is_some()
            })
}

#[cfg(test)]
mod tests;
