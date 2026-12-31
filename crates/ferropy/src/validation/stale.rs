//! Reject tests that ty decides from the last assignment to an attribute or
//! an item.
//!
//! ty gives an attribute, or an item under a literal key, the type of the
//! value the code last assigned, even after a call that assigns another. A
//! test of such a value can hide code that runs from ty, which leaves that
//! code without types to emit. It can also give a variable only the value that
//! one branch assigns, although that branch may not run, or a type that a
//! comparison with the value does not prove.

use std::collections::HashSet;

use ruff_db::files::File;
use ruff_python_ast::{
    CmpOp, Comprehension, ExceptHandler, Expr, ExprAttribute, ExprCall, ExprName, ExprRef,
    ExprSubscript, Identifier, Pattern, PatternMatchAs, Singleton, Stmt, StmtMatch,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type, UnionType, ide_support},
};

use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Action, Classes, MemberKind},
        narrowing,
    },
    diagnostics::Report,
    program::{Module, Program},
    rust_type,
    syntax::Unsupported,
};

/// Report the tests whose outcome ty takes from the last assignment to an
/// attribute or an item, where the outcome changes what ty finds about the
/// code around the test.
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
                end: None,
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
    // Where the function around the code ends, if it returns `None` and
    // nothing runs again or later in it once a statement there has ended.
    end: Option<TextSize>,
    stale: &'t mut HashSet<Stale>,
    found: Vec<TextRange>,
}

impl<'db> Tests<'_, '_, 'db> {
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
        // The gate rejects assignments to the attributes of an enumeration.
        if self.classes.entries[class].enumeration.is_some() {
            return false;
        }
        let Some(read) = attr.inferred_type(model) else {
            return true;
        };
        let name = self.classes.mangled(self.class, &attr.attr);
        let holds =
            |ty: Option<Type>| ty.is_some_and(|ty| ty.is_assignable_to(db, &environment, read));
        // In a generic class, the type of an assigned value names type variables,
        // which only the type of the attribute itself replaces.
        let attribute = ide_support::static_member_type_for_attribute(model, attr);
        if holds(attribute) {
            return false;
        }
        // `setattr` can assign any value of the attribute's own type.
        if self.classes.reflects(class, &name, false) {
            return true;
        }
        self.classes.sharing(class, &name).any(|index| {
            let class = &self.classes.entries[index];
            class
                .assignments
                .iter()
                .filter(|assignment| assignment.name == name)
                .any(|assignment| match assignment.action {
                    Action::Bind => {
                        let model = &self.program.modules[assignment.module].model;
                        !holds(assignment.target.inferred_type(model))
                    }
                    // The attribute holds the result, which its type covers.
                    Action::Augment => true,
                    Action::Declare | Action::Delete => false,
                })
                || class.members.iter().any(|member| {
                    let model = &self.program.modules[class.module].model;
                    member.name == name
                        && matches!(member.kind, MemberKind::Value(value)
                            if !holds(value.inferred_type(model)))
                })
        })
    }

    // Report whether the type of an item leaves out a value that the list or
    // dictionary can hold, or that the object's `__getitem__` can return.
    fn narrowed_item(&self, item: &ExprSubscript) -> bool {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        let Some(container) = item.value.inferred_type(model) else {
            return false;
        };
        let read = item.inferred_type(model);
        let covers = |held: Type<'db>| {
            read.is_some_and(|read| held.is_assignable_to(db, &environment, read))
        };
        rust_type::elements(db, container)
            .into_iter()
            .any(|container| {
                let returned = self
                    .classes
                    .item_type(self.program, model, container, self.class);
                if let Some((returned, generic)) = returned {
                    // ty exposes the declared type only with its type variables.
                    // The other reads of the item show what a test proved.
                    let suite = self.module.parsed.suite();
                    return !covers(returned)
                        && (!generic
                            || narrowing::item_types(model, suite, item)
                                .into_iter()
                                .any(|read| !covers(read)));
                }
                [(KnownClass::List, 0), (KnownClass::Dict, 1)]
                    .into_iter()
                    .filter_map(|(class, position)| {
                        let specialization =
                            rust_type::specialization(db, &environment, container, class)?;
                        specialization.types(db).get(position).copied()
                    })
                    .any(|held| !covers(held))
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

    // The outcome that ty finds for a test, if it finds one.
    fn outcome(&self, test: ExprRef) -> Option<bool> {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        let ty = test.inferred_type(model)?;
        let truthy = ty.is_assignable_to(db, &environment, Type::AlwaysTruthy);
        let falsy = ty.is_assignable_to(db, &environment, Type::AlwaysFalsy);
        // `Any` is assignable to both.
        (truthy != falsy).then_some(truthy)
    }

    // `guards` tells whether the test decides if a binding or a jump runs.
    fn test(&mut self, test: &Expr, guards: bool) {
        if self.outcome(test.into()).is_some()
            && (guards || analysis::prunes(&self.module.model, self.scope))
            && !self
                .found
                .iter()
                .any(|found| found.contains_range(test.range()))
            && self.depends(test)
        {
            self.found.push(test.range());
        }
    }

    // Report `at` if it tests whether two values are equal, the same or one in
    // the other, where one can come from such an assignment and the other
    // names a variable that ty then narrows to it.
    fn compare(&mut self, at: TextRange, left: &Expr, right: &Expr) {
        let narrows = |variable, value| self.names_narrowable(variable) && self.depends(value);
        if (narrows(left, right) || narrows(right, left))
            && !self.found.iter().any(|found| found.contains_range(at))
        {
            self.found.push(at);
        }
    }

    // Report whether comparing `expr` can narrow a variable. A comparison
    // leaves a variable of one literal, of one class other than `bool`, or of
    // an annotation such as `float`, which allows an `int` too, alone.
    fn names_narrowable(&self, expr: &Expr) -> bool {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        let instance = |class: KnownClass| class.to_instance(db, &environment);
        let numbers = [KnownClass::Int, KnownClass::Float, KnownClass::Complex].map(instance);
        variables(expr)
            .into_iter()
            .any(|name| match name.inferred_type(model) {
                Some(Type::LiteralValue(_)) => false,
                Some(Type::Union(union)) => !union
                    .elements(db)
                    .iter()
                    .all(|element| numbers.contains(element)),
                Some(ty @ Type::NominalInstance(_)) => ty == instance(KnownClass::Bool),
                _ => true,
            })
    }

    // Report whether skipping a part of `stmt` changes what ty finds about
    // the code that runs after it.
    fn guards(&self, stmt: &Stmt) -> bool {
        let mut effects = Effects {
            model: &self.module.model,
            found: false,
        };
        effects.visit_stmt(stmt);
        effects.found && self.end != Some(stmt.end())
    }

    // Report whether ty can find that one of the cases always matches.
    fn matches(&self, stmt: &StmtMatch) -> bool {
        let patterns = stmt.cases.iter().filter(|case| {
            let guard = case.guard.as_deref();
            guard.is_none_or(|guard| self.outcome(guard.into()) == Some(true))
        });
        self.covers(patterns.map(|case| &case.pattern).collect(), &stmt.subject)
    }

    // Report whether ty can find that one of `patterns` matches every value
    // of `subject`. Patterns that ty may treat in other ways count as matches.
    fn covers(&self, mut patterns: Vec<&Pattern>, subject: &Expr) -> bool {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        let mut values = Vec::new();
        let mut sequences = Vec::new();
        while let Some(pattern) = patterns.pop() {
            let value = match pattern {
                Pattern::MatchOr(pattern) => {
                    patterns.extend(&pattern.patterns);
                    continue;
                }
                Pattern::MatchAs(PatternMatchAs {
                    pattern: Some(pattern),
                    ..
                }) => {
                    patterns.push(pattern);
                    continue;
                }
                Pattern::MatchSequence(pattern) => {
                    sequences.push(pattern.patterns.as_slice());
                    continue;
                }
                Pattern::MatchValue(pattern) => pattern.value.inferred_type(model),
                Pattern::MatchSingleton(pattern) => Some(match pattern.value {
                    Singleton::None => Type::none(db, &environment),
                    Singleton::True => Type::bool_literal(true),
                    Singleton::False => Type::bool_literal(false),
                }),
                _ => None,
            };
            let Some(value) = value else {
                return true;
            };
            values.push(value);
        }
        if !sequences.is_empty() {
            let Expr::Tuple(tuple) = subject else {
                return true;
            };
            if tuple.iter().any(Expr::is_starred_expr)
                || sequences
                    .iter()
                    .flat_map(|items| items.iter())
                    .any(Pattern::is_match_star)
            {
                return true;
            }
            sequences.retain(|items| items.len() == tuple.len());
            return !sequences.is_empty()
                && tuple.iter().enumerate().all(|(position, item)| {
                    self.covers(
                        sequences.iter().map(|items| &items[position]).collect(),
                        item,
                    )
                });
        }
        subject.inferred_type(model).is_none_or(|subject| {
            let values = UnionType::from_elements(db, &environment, values);
            subject.is_assignable_to(db, &environment, values)
        })
    }

    fn subject(&mut self, stmt: &StmtMatch, guards: bool) {
        for case in &stmt.cases {
            let mut values = Values(Vec::new());
            values.visit_pattern(&case.pattern);
            for value in values.0 {
                self.compare(value.range(), &stmt.subject, value);
            }
        }
        if !self.depends(&stmt.subject) {
            return;
        }
        let model = &self.module.model;
        let mut hides = false;
        let mut exhaustive = false;
        for case in &stmt.cases {
            hides |= analysis::unreachable(model, case.body[0].range());
            exhaustive |= case.guard.is_none() && case.pattern.is_irrefutable();
            let mut captures = Captures(Vec::new());
            captures.visit_pattern(&case.pattern);
            for name in captures.0 {
                self.stale.insert(self.local(name));
            }
        }
        // Where ty finds that a case always matches, it hides the later cases,
        // or the code after a match without a case for any value.
        if hides
            || !exhaustive && (guards || analysis::prunes(model, self.scope)) && self.matches(stmt)
        {
            self.found.push(stmt.subject.range());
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

// The variables that `expr` names other than to call them or read their
// attributes. A test of `expr` can narrow them.
fn variables(expr: &Expr) -> Vec<&ExprName> {
    struct Names<'e>(Vec<&'e ExprName>);
    impl<'e> Visitor<'e> for Names<'e> {
        fn visit_expr(&mut self, expr: &'e Expr) {
            match expr {
                Expr::Name(name) => self.0.push(name),
                Expr::Attribute(attr) if attr.value.is_name_expr() => {}
                Expr::Call(call) if call.func.is_name_expr() => {
                    self.visit_arguments(&call.arguments);
                }
                _ => visitor::walk_expr(self, expr),
            }
        }
    }
    let mut names = Names(Vec::new());
    names.visit_expr(expr);
    names.0
}

// The values that a pattern compares with.
struct Values<'p>(Vec<&'p Expr>);

impl<'p> Visitor<'p> for Values<'p> {
    fn visit_pattern(&mut self, pattern: &'p Pattern) {
        if let Pattern::MatchValue(value) = pattern {
            self.0.push(&value.value);
        }
        visitor::walk_pattern(self, pattern);
    }
}

// Find a binding, or a statement after which the next one may not run.
struct Effects<'m, 'db> {
    model: &'m SemanticModel<'db>,
    found: bool,
}

impl<'v> Visitor<'v> for Effects<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'v Stmt) {
        self.found |= match stmt {
            Stmt::Return(_)
            | Stmt::Raise(_)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::Assert(_)
            | Stmt::While(_)
            | Stmt::FunctionDef(_)
            | Stmt::ClassDef(_)
            | Stmt::Import(_)
            | Stmt::ImportFrom(_) => true,
            Stmt::Expr(s) => s
                .value
                .inferred_type(self.model)
                .is_none_or(|ty| ty == Type::Never),
            Stmt::Try(s) => s.handlers.iter().any(|handler| {
                let ExceptHandler::ExceptHandler(handler) = handler;
                handler.name.is_some()
            }),
            _ => false,
        };
        if !self.found {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'v Expr) {
        self.found |= expr.as_name_expr().is_some_and(|name| !name.ctx.is_load());
        visitor::walk_expr(self, expr);
    }

    fn visit_comprehension(&mut self, comprehension: &'v Comprehension) {
        // The target belongs to the comprehension's own scope.
        self.visit_expr(&comprehension.iter);
        for condition in &comprehension.ifs {
            self.visit_expr(condition);
        }
    }

    fn visit_pattern(&mut self, pattern: &'v Pattern) {
        self.found |= pattern.capture_name().is_some();
        visitor::walk_pattern(self, pattern);
    }
}

// The names that a pattern binds.
struct Captures<'p>(Vec<&'p Identifier>);

impl<'p> Visitor<'p> for Captures<'p> {
    fn visit_pattern(&mut self, pattern: &'p Pattern) {
        self.0.extend(pattern.capture_name());
        visitor::walk_pattern(self, pattern);
    }
}

impl<'v> Visitor<'v> for Tests<'_, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'v Stmt) {
        if analysis::unreachable(&self.module.model, stmt.range()) {
            return;
        }
        let outer = (self.class, self.scope, self.function, self.end);
        match stmt {
            Stmt::ClassDef(class) => {
                self.class = Some(self.classes.defined_by(&self.module.model, class));
            }
            Stmt::FunctionDef(def) => {
                self.scope = def.range();
                self.function.get_or_insert(def.range());
                self.end = def
                    .returns
                    .as_ref()
                    .is_some_and(|returns| returns.is_none_literal_expr())
                    .then(|| def.end());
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
            Stmt::For(s) => {
                self.assign(&s.target, &s.iter);
                self.end = None;
            }
            Stmt::While(s) => {
                self.test(&s.test, self.guards(stmt));
                self.end = None;
            }
            Stmt::Try(_) | Stmt::With(_) => self.end = None,
            Stmt::Assert(s) => self.test(&s.test, false),
            Stmt::If(s) => {
                let guards = self.guards(stmt);
                self.test(&s.test, guards);
                for clause in &s.elif_else_clauses {
                    if let Some(test) = &clause.test {
                        self.test(test, guards);
                    }
                }
            }
            Stmt::Match(s) => {
                let guards = self.guards(stmt);
                self.subject(s, guards);
                for (index, case) in s.cases.iter().enumerate() {
                    if let Some(guard) = &case.guard {
                        // ty narrows the subject in the later cases as if
                        // the guard had the outcome it finds.
                        self.test(guard, guards || index + 1 < s.cases.len());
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
        (self.class, self.scope, self.function, self.end) = outer;
    }

    fn visit_expr(&mut self, expr: &'v Expr) {
        if analysis::unreachable(&self.module.model, expr.range()) {
            return;
        }
        match expr {
            Expr::If(ternary) => self.test(&ternary.test, false),
            Expr::BoolOp(operation) => {
                for (index, test) in operation.values.iter().enumerate() {
                    // ty narrows the names in the other operands as if this
                    // one had the outcome it finds.
                    let narrows = operation
                        .values
                        .iter()
                        .enumerate()
                        .any(|(other, value)| other != index && !variables(value).is_empty());
                    if narrows || index + 1 < operation.values.len() {
                        self.test(test, narrows);
                    }
                }
            }
            Expr::Compare(comparison) => {
                for (op, pair) in comparison.ops.iter().zip(comparison.operands.windows(2)) {
                    if !matches!(op, CmpOp::Lt | CmpOp::LtE | CmpOp::Gt | CmpOp::GtE) {
                        self.compare(comparison.range(), &pair[0], &pair[1]);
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
            self.test(condition, false);
        }
        visitor::walk_comprehension(self, comprehension);
    }
}

#[cfg(test)]
mod tests;
