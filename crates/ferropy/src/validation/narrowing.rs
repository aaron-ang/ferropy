//! Reject tests that ty decides from the last assignment to an attribute or
//! an item.
//!
//! ty gives an attribute, or an item under a literal key, the type of the
//! value the code last assigned, even after a call that assigns another. A
//! test of such a value can hide code that runs from ty, which leaves that
//! code without types to emit.

use std::collections::HashSet;

use ruff_db::files::File;
use ruff_python_ast::{
    Comprehension, Expr, ExprAttribute, ExprCall, ExprSubscript, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{
    HasType,
    types::{KnownClass, Type},
};

use crate::{
    analysis::{
        self,
        classes::{Action, Classes, MemberKind},
    },
    diagnostics::Report,
    program::{Module, Program},
    syntax::Unsupported,
};

/// Report the tests whose outcome ty takes from the last assignment to an
/// attribute or an item, where the scope has code that ty thinks never runs.
pub(super) fn check(program: &Program, classes: &Classes, report: &mut Report) {
    let mut stale = HashSet::new();
    let mut reported = Vec::new();
    loop {
        let known = stale.len();
        reported.clear();
        for module in &program.modules {
            if !module.parsed.has_valid_syntax() {
                continue;
            }
            let mut tests = Tests {
                program,
                classes,
                module,
                class: None,
                scope: module.parsed.syntax().range(),
                function: None,
                stale: &mut stale,
                found: Vec::new(),
            };
            tests.visit_body(module.parsed.suite());
            let file = module.model.file();
            reported.extend(tests.found.into_iter().map(|range| (file, range)));
        }
        if stale.len() == known {
            break;
        }
    }
    let construct = "test that ty decides from the last assignment to an attribute or item, \
                     which a call could change,";
    for (file, range) in reported {
        let message = Unsupported::new(construct, false).message();
        report.add(file, range, "unsupported-operation", message);
    }
}

// The name of a variable or attribute whose type can come from such an
// assignment. A local name belongs to the outermost function around it. Module
// variables and attributes of the same name share the finding, which only
// rejects more of the tests that ty decides.
#[derive(PartialEq, Eq, Hash)]
struct Stale {
    local: Option<(File, TextRange)>,
    name: String,
}

impl Stale {
    fn shared(name: &str) -> Self {
        Self {
            local: None,
            name: name.to_owned(),
        }
    }
}

struct Tests<'t, 'a, 'db> {
    program: &'t Program<'db>,
    classes: &'t Classes<'a, 'db>,
    module: &'t Module<'db>,
    class: Option<usize>,
    // The function around the code, or the module.
    scope: TextRange,
    // The outermost function around the code.
    function: Option<TextRange>,
    stale: &'t mut HashSet<Stale>,
    found: Vec<TextRange>,
}

impl Tests<'_, '_, '_> {
    // The key of a name that the code around it binds.
    fn local(&self, name: &str) -> Stale {
        let file = self.module.model.file();
        Stale {
            local: self.function.map(|function| (file, function)),
            name: name.to_owned(),
        }
    }

    // Report whether an attribute's type leaves out a value that the program
    // assigns to it.
    fn narrowed(&self, attr: &ExprAttribute) -> bool {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        let Some((class, _)) = attr
            .value
            .inferred_type(model)
            .and_then(|ty| self.classes.exact(model, ty, self.class))
        else {
            return false;
        };
        let Some(read) = attr.inferred_type(model) else {
            return true;
        };
        let name = self.classes.mangled(self.class, &attr.attr);
        let holds =
            |ty: Option<Type>| ty.is_some_and(|ty| ty.is_assignable_to(db, &environment, read));
        let class = &self.classes.classes[class];
        class
            .assignments
            .iter()
            .filter(|assignment| assignment.name == name)
            .any(|assignment| match assignment.action {
                Action::Bind => {
                    let model = &self.program.modules[assignment.module].model;
                    !holds(assignment.target.inferred_type(model))
                }
                Action::Augment => true,
                Action::Declare | Action::Delete => false,
            })
            || class.members.iter().any(|member| {
                member.name == name
                    && matches!(member.kind, MemberKind::Value(value)
                        if !holds(value.inferred_type(&self.program.modules[class.module].model)))
            })
    }

    // Report whether the type of a list's or dictionary's item leaves out a
    // value that the container can hold.
    fn narrowed_item(&self, item: &ExprSubscript) -> bool {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        let Some(container) = item.value.inferred_type(model) else {
            return false;
        };
        let held = [(KnownClass::List, 0), (KnownClass::Dict, 1)]
            .into_iter()
            .find_map(|(class, position)| {
                let specialization = container.known_specialization(db, &environment, class)?;
                specialization.types(db).get(position).copied()
            });
        held.is_some_and(|held| {
            item.inferred_type(model)
                .is_none_or(|read| !held.is_assignable_to(db, &environment, read))
        })
    }

    // Report whether the type of `expr` can come from the last assignment to
    // an attribute or an item.
    fn depends(&self, expr: &Expr) -> bool {
        struct Reads<'r, 't, 'a, 'db>(&'r Tests<'t, 'a, 'db>, bool);
        impl Visitor<'_> for Reads<'_, '_, '_, '_> {
            fn visit_expr(&mut self, expr: &Expr) {
                self.1 |= match expr {
                    Expr::Name(name) => {
                        let key = if analysis::module_level(&self.0.module.model, name) {
                            Stale::shared(&name.id)
                        } else {
                            self.0.local(&name.id)
                        };
                        self.0.stale.contains(&key)
                    }
                    Expr::Attribute(attr) => {
                        self.0.stale.contains(&Stale::shared(&attr.attr)) || self.0.narrowed(attr)
                    }
                    Expr::Subscript(item) if !item.slice.is_slice_expr() => {
                        self.0.narrowed_item(item)
                    }
                    _ => false,
                };
                if !self.1 {
                    visitor::walk_expr(self, expr);
                }
            }
        }
        let mut reads = Reads(self, false);
        reads.visit_expr(expr);
        reads.1
    }

    fn test(&mut self, test: &Expr) {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        let Some(ty) = test.inferred_type(model) else {
            return;
        };
        let is = |outcome| ty.is_assignable_to(db, &environment, outcome);
        // `Any` is assignable to both.
        if is(Type::AlwaysTruthy) != is(Type::AlwaysFalsy)
            && analysis::prunes(model, self.scope)
            && self.depends(test)
        {
            self.found.push(test.range());
        }
    }

    fn assign(&mut self, target: &Expr, value: &Expr) {
        if self.depends(value) {
            self.mark(target);
        }
    }

    fn mark(&mut self, target: &Expr) {
        match target {
            Expr::Name(name) => {
                self.stale.insert(self.local(&name.id));
            }
            Expr::Attribute(attr) => {
                self.stale.insert(Stale::shared(&attr.attr));
            }
            Expr::Tuple(tuple) => tuple.iter().for_each(|target| self.mark(target)),
            Expr::List(list) => list.iter().for_each(|target| self.mark(target)),
            Expr::Starred(starred) => self.mark(&starred.value),
            Expr::Subscript(subscript) => self.mark(&subscript.value),
            _ => {}
        }
    }

    // A lambda's parameters take their types from the call's arguments.
    fn mark_lambdas(&mut self, call: &ExprCall) {
        let values = || {
            let keywords = call.arguments.keywords.iter().map(|keyword| &keyword.value);
            call.arguments.args.iter().chain(keywords)
        };
        if values().any(Expr::is_lambda_expr) && values().any(|value| self.depends(value)) {
            for lambda in values().filter_map(Expr::as_lambda_expr) {
                for parameter in lambda.parameters.iter().flat_map(|all| all.iter()) {
                    self.stale.insert(self.local(parameter.name()));
                }
            }
        }
    }
}

impl<'v> Visitor<'v> for Tests<'_, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'v Stmt) {
        if analysis::unreachable(&self.module.model, stmt.range()) {
            return;
        }
        let outer = (self.class, self.scope, self.function);
        match stmt {
            Stmt::ClassDef(class) => {
                self.class = Some(self.classes.defined_by(&self.module.model, class));
            }
            Stmt::FunctionDef(def) => {
                self.scope = def.range();
                self.function.get_or_insert(def.range());
            }
            Stmt::Assign(assign) => {
                for target in &assign.targets {
                    self.assign(target, &assign.value);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.assign(&assign.target, value);
                }
            }
            Stmt::AugAssign(assign) => self.assign(&assign.target, &assign.value),
            Stmt::For(s) => self.assign(&s.target, &s.iter),
            Stmt::While(s) => self.test(&s.test),
            Stmt::Assert(s) => self.test(&s.test),
            Stmt::If(s) => {
                self.test(&s.test);
                for clause in &s.elif_else_clauses {
                    if let Some(test) = &clause.test {
                        self.test(test);
                    }
                }
            }
            Stmt::ImportFrom(import) => {
                for alias in &import.names {
                    if let Some(name) = &alias.asname
                        && self.stale.contains(&Stale::shared(&alias.name))
                    {
                        self.stale.insert(self.local(name));
                    }
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        (self.class, self.scope, self.function) = outer;
    }

    fn visit_expr(&mut self, expr: &'v Expr) {
        if analysis::unreachable(&self.module.model, expr.range()) {
            return;
        }
        match expr {
            Expr::If(ternary) => self.test(&ternary.test),
            Expr::BoolOp(operation) => {
                if let [tests @ .., _] = operation.values.as_slice() {
                    for test in tests {
                        self.test(test);
                    }
                }
            }
            Expr::Named(named) => self.assign(&named.target, &named.value),
            Expr::Call(call) => self.mark_lambdas(call),
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }

    fn visit_comprehension(&mut self, comprehension: &'v Comprehension) {
        self.assign(&comprehension.target, &comprehension.iter);
        for condition in &comprehension.ifs {
            self.test(condition);
        }
        visitor::walk_comprehension(self, comprehension);
    }
}
