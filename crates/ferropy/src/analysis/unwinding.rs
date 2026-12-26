//! Find the reads around `try` statements whose types ty infers without a
//! path that ends a clause early.
//!
//! ty checks a `finally` clause once, with the types at the end of the clauses
//! before it. It ignores what the clause assigns when an exception or a jump
//! leaves through it, and it does not see that formatting or hashing a value
//! can raise. This follows every path through a scope, with the types that
//! each variable can hold there. A read is safe where its type also covers the
//! values that arrive on the paths that ty ignores.
//!
//! TODO: ty releases after 0.0.25 follow exceptions and jumps into `finally`
//! (<https://github.com/astral-sh/ruff/pull/24886>). After upgrading, remove the
//! checks that this makes redundant.

mod places;
mod state;

use std::{collections::HashMap, mem};

use ruff_python_ast::{
    Alias, Comprehension, ExceptHandler, Expr, ExprName, InterpolatedElement,
    InterpolatedStringElement, Operator, Parameters, Stmt, StmtAugAssign, StmtDelete, StmtFor,
    StmtFunctionDef, StmtIf, StmtTry, StmtWhile,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{
    HasType, SemanticModel,
    types::{KnownClass, Type},
};

use self::{
    places::{Places, Uses, imported, place},
    state::{Finally, Handlers, Held, Jump, Raise, State, Target, Value, ignored, join},
};
use crate::{
    analysis::{self, exceptions},
    rust_type::{self, RustType},
    syntax::Unsupported,
};

/// Report the reads and clauses in a scope that ty analyzes without a path
/// that ends a clause of a `try` statement early.
pub(crate) fn unproven(
    model: &SemanticModel,
    parameters: Option<&Parameters>,
    body: &[Stmt],
) -> Vec<(TextRange, Unsupported)> {
    let mut places = Places::new(model);
    places.visit_body(body);
    if !places.tries {
        return Vec::new();
    }
    for parameter in parameters.into_iter().flat_map(Parameters::iter) {
        places.store(parameter.name().to_string());
    }

    let mut flow = Flow {
        model,
        state: Some(places.initial()),
        places,
        targets: Vec::new(),
        version: 0,
        hidden: Vec::new(),
        harmless: false,
        found: HashMap::new(),
    };
    for parameter in parameters.into_iter().flat_map(Parameters::iter) {
        let ty = parameter.as_parameter().inferred_type(model);
        flow.store(parameter.name().as_str(), ty.map_or(Held::Any, Held::Type));
    }
    flow.visit_body(body);
    let mut found: Vec<_> = flow.found.into_iter().collect();
    found.sort_by_key(|(range, _)| (range.start(), range.end()));
    found
}

struct Flow<'a, 'db> {
    model: &'a SemanticModel<'db>,
    places: Places<'a, 'db>,
    // `None` where no path arrives.
    state: Option<State<'db>>,
    // Changes with the state.
    version: usize,
    targets: Vec<Target<'db>>,
    // Names that the nested scopes around the code bind for themselves.
    hidden: Vec<Vec<&'a str>>,
    // Whether the code only prints what it reads or computes with it.
    harmless: bool,
    found: HashMap<TextRange, Unsupported>,
}

impl<'a, 'db> Flow<'a, 'db> {
    fn set(&mut self, state: Option<State<'db>>) {
        self.state = state;
        self.version += 1;
    }

    // Run `visit` on a path that may be skipped.
    fn optional(&mut self, visit: impl FnOnce(&mut Self)) {
        let skipped = self.state.clone();
        visit(self);
        let mut state = self.state.take();
        join(&mut state, skipped);
        self.set(state);
    }

    fn raise(&mut self, raise: Raise) {
        let Some(state) = &self.state else { return };
        let unseen = matches!(raise, Raise::Unseen | Raise::UnseenValueError);
        for target in self.targets.iter_mut().rev() {
            let entry = || {
                let state = Some(state.clone());
                if unseen { ignored(state) } else { state }
            };
            match target {
                Target::Loop { .. } => {}
                Target::Handlers(handlers) => {
                    if raise == Raise::UnseenValueError {
                        join(&mut handlers.value_error, entry());
                        handlers.unseen_value_error = true;
                    } else if unseen {
                        join(&mut handlers.any, entry());
                        handlers.unseen = true;
                    } else if handlers.version.replace(self.version) != Some(self.version) {
                        join(&mut handlers.any, entry());
                    }
                    if handlers.catches_all {
                        return;
                    }
                }
                Target::Finally(clause) => {
                    let known = clause.version == Some(self.version);
                    match raise {
                        Raise::Seen if known => {}
                        Raise::Seen => {
                            join(&mut clause.raised, entry());
                            clause.version = Some(self.version);
                        }
                        Raise::Statement => join(&mut clause.raises, entry()),
                        Raise::Unseen => join(&mut clause.unseen, entry()),
                        Raise::UnseenValueError => {
                            join(&mut clause.unseen_value_error, entry());
                        }
                    }
                    return;
                }
            }
        }
    }

    fn jump(&mut self, jump: Jump) {
        let state = self.state.take();
        self.set(None);
        for target in self.targets.iter_mut().rev() {
            let entry = match (target, jump) {
                (Target::Finally(clause), Jump::Return) => &mut clause.returns,
                (
                    Target::Finally(Finally { breaks, .. }) | Target::Loop { breaks, .. },
                    Jump::Break,
                ) => breaks,
                (
                    Target::Finally(Finally { continues, .. }) | Target::Loop { continues, .. },
                    Jump::Continue,
                ) => continues,
                _ => continue,
            };
            join(entry, state);
            return;
        }
    }

    fn reject(&mut self, range: TextRange, construct: impl Into<String>) {
        self.found
            .entry(range)
            .or_insert_with(|| Unsupported::new(construct.into(), true));
    }

    fn represented(&self, ty: Type<'db>) -> Option<RustType> {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        rust_type::to_rust_type(db, &environment, ty).ok()
    }

    fn scalars(&self) -> [Type<'db>; 5] {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        [
            KnownClass::Bool,
            KnownClass::Int,
            KnownClass::Float,
            KnownClass::Complex,
            KnownClass::Str,
        ]
        .map(|class| class.to_instance(db, &environment))
    }

    // Report whether `ty` shows nothing about a value beyond its class.
    fn general(&self, ty: Type<'db>) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let covers = |class: &Type<'db>| class.is_assignable_to(db, &environment, ty);
        match self.represented(ty) {
            Some(RustType::Number) => {
                let [_, numbers @ .., _] = self.scalars();
                numbers.iter().filter(|class| covers(class)).count() > 1
            }
            Some(represented) => self
                .scalars()
                .iter()
                .any(|class| covers(class) && self.represented(*class) == Some(represented)),
            None => false,
        }
    }

    // Report whether a read of type `ty` covers a value. The code around a
    // harmless read depends only on the representation.
    fn covers(&self, uses: &Uses<'db>, ty: Type<'db>, held: Held<'db>, harmless: bool) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        match held {
            Held::Type(other) => {
                other.is_assignable_to(db, &environment, ty)
                    || harmless
                        && self
                            .represented(ty)
                            .is_some_and(|ty| self.represented(other) == Some(ty))
            }
            // Before a test narrows a variable, it reads the whole type.
            Held::Initial => {
                !uses.stored
                    && uses
                        .loads
                        .iter()
                        .all(|load| load.is_assignable_to(db, &environment, ty))
                    || self.general(ty)
            }
            Held::Any => self.general(ty),
        }
    }

    fn load(&mut self, expr: &Expr, place: &str) {
        let Some(ty) = expr
            .inferred_type(self.model)
            .filter(|ty| !matches!(ty, Type::Never))
        else {
            return;
        };
        let index = self.places.indexes[place];
        let Some(state) = &self.state else { return };
        let uses = &self.places.uses[index];
        let value = &state[index];
        if value.ignored.is_empty() && value.known == [Held::Type(ty)] {
            return;
        }
        let covered = |harmless| {
            value
                .ignored
                .iter()
                .all(|held| self.covers(uses, ty, *held, harmless))
        };
        // Tests narrow the ignored values like the others from here on.
        let proven = covered(false);
        if !(proven || self.harmless && covered(true)) {
            self.reject(
                expr.range(),
                format!(
                    "reading `{}` where a `try` statement that ends early can leave another type",
                    place.split('[').next().unwrap_or_default()
                ),
            );
        }
        if let Some(state) = &mut self.state {
            state[index].known = vec![Held::Type(ty)];
            if proven {
                state[index].ignored.clear();
            }
        }
        self.version += 1;
    }

    fn assign(&mut self, place: &str, value: Value<'db>) {
        if self.hides(place) {
            return;
        }
        let Some(state) = &mut self.state else { return };
        state[self.places.indexes[place]] = value;
        // Its items are those of another value now.
        for (item, index) in &self.places.indexes {
            if item
                .strip_prefix(place)
                .is_some_and(|rest| rest.starts_with('['))
            {
                state[*index] = Value {
                    known: vec![Held::Initial],
                    ignored: Vec::new(),
                };
            }
        }
        self.version += 1;
    }

    fn store(&mut self, place: &str, held: Held<'db>) {
        self.assign(
            place,
            Value {
                known: vec![held],
                ignored: Vec::new(),
            },
        );
    }

    fn hides(&self, place: &str) -> bool {
        let name = place.split('[').next().unwrap_or_default();
        self.hidden.iter().any(|names| names.contains(&name))
    }

    fn target(&mut self, target: &'a Expr) {
        match target {
            Expr::Tuple(tuple) => tuple.elts.iter().for_each(|target| self.target(target)),
            Expr::List(list) => list.elts.iter().for_each(|target| self.target(target)),
            Expr::Starred(starred) => self.target(&starred.value),
            _ => {
                if !target.is_name_expr() {
                    visitor::walk_expr(self, target);
                    self.raise(Raise::Seen);
                }
                if let Some(place) = place(target) {
                    let ty = target.inferred_type(self.model);
                    self.store(&place, ty.map_or(Held::Any, Held::Type));
                }
            }
        }
    }

    // The types that an augmented assignment can store. ty records only the
    // type that it reads.
    fn augmented(&self, target: &Expr, op: Operator, value: &Expr) -> Vec<Held<'db>> {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let old = target.inferred_type(self.model);
        let operands: Vec<_> = [old, value.inferred_type(self.model)]
            .into_iter()
            .flatten()
            .collect();
        let [_, int, float, complex, string] = self.scalars();
        let mut held = Vec::new();
        for class in [int, float, complex, string] {
            let is = |ty: &Type<'db>| {
                ty.is_assignable_to(db, &environment, class)
                    || self.represented(*ty) == self.represented(class)
            };
            let divides = class == float && matches!(op, Operator::Div | Operator::Pow);
            if divides && !held.is_empty() || operands.iter().any(is) {
                held.push(Held::Type(class));
            }
        }
        // These change their left operand and store it again.
        let mutable = [KnownClass::List, KnownClass::Set, KnownClass::Dict]
            .iter()
            .any(|class| {
                old.is_some_and(|old| {
                    old.is_assignable_to(db, &environment, class.to_instance(db, &environment))
                })
            });
        if mutable {
            held.extend(old.map(Held::Type));
        }
        if held.is_empty() {
            held.push(Held::Any);
        }
        held
    }

    // Report whether `expr` computes a value whose type shows nothing about
    // its operands beyond their classes.
    fn computes(&self, expr: &Expr) -> bool {
        let operation = match expr {
            Expr::BinOp(_) | Expr::Compare(_) | Expr::FString(_) | Expr::UnaryOp(_) => true,
            Expr::Call(call) => analysis::builtin(self.model, &call.func, "str"),
            _ => false,
        };
        operation
            && expr
                .inferred_type(self.model)
                .is_some_and(|ty| self.general(ty))
    }

    // Run a loop until its paths add nothing to the state at its head, and
    // leave that state. `head` runs before each iteration.
    fn repeat(&mut self, head: impl Fn(&mut Self), body: &'a [Stmt]) {
        let mut start = self.state.clone();
        let breaks = loop {
            head(self);
            self.targets.push(Target::Loop {
                breaks: None,
                continues: None,
            });
            self.visit_body(body);
            let Some(Target::Loop { breaks, continues }) = self.targets.pop() else {
                unreachable!("the loop pops what it pushed");
            };
            let mut next = start.clone();
            join(&mut next, self.state.take());
            join(&mut next, continues);
            self.set(next.clone());
            if next == start {
                break breaks;
            }
            start = next;
        };
        self.targets.push(Target::Loop {
            breaks,
            continues: None,
        });
    }

    // Leave the loop that `repeat` ran, after its `else` clause.
    fn finish(&mut self) {
        let mut state = self.state.take();
        if let Some(Target::Loop { breaks, .. }) = self.targets.pop() {
            join(&mut state, breaks);
        }
        self.set(state);
    }

    fn r#while(&mut self, statement: &'a StmtWhile) {
        let endless = statement
            .test
            .as_boolean_literal_expr()
            .is_some_and(|test| test.value);
        let test = |flow: &mut Self| {
            flow.visit_expr(&statement.test);
            flow.raise(Raise::Seen);
        };
        self.repeat(test, &statement.body);
        if endless {
            self.set(None);
        } else {
            test(self);
        }
        // The clause's jumps leave an outer loop.
        let exits = self.targets.pop();
        self.visit_body(&statement.orelse);
        self.targets.extend(exits);
        self.finish();
    }

    fn r#for(&mut self, statement: &'a StmtFor) {
        self.visit_expr(&statement.iter);
        self.raise(Raise::Seen);
        let next = |flow: &mut Self| {
            flow.raise(Raise::Seen);
            flow.target(&statement.target);
        };
        self.repeat(next, &statement.body);
        let exits = self.targets.pop();
        self.visit_body(&statement.orelse);
        self.targets.extend(exits);
        self.finish();
    }

    fn r#if(&mut self, statement: &'a StmtIf) {
        self.visit_expr(&statement.test);
        self.raise(Raise::Seen);
        let mut skipped = self.state.clone();
        self.visit_body(&statement.body);
        let mut end = self.state.take();
        let mut complete = false;
        for clause in &statement.elif_else_clauses {
            self.set(skipped.take());
            if let Some(test) = &clause.test {
                self.visit_expr(test);
                self.raise(Raise::Seen);
                skipped.clone_from(&self.state);
            } else {
                complete = true;
            }
            self.visit_body(&clause.body);
            join(&mut end, self.state.take());
        }
        if !complete {
            join(&mut end, skipped);
        }
        self.set(end);
    }

    fn augment(&mut self, assign: &'a StmtAugAssign) {
        let harmless = mem::replace(&mut self.harmless, true);
        self.visit_expr(&assign.target);
        self.harmless = harmless;
        self.visit_expr(&assign.value);
        self.raise(Raise::Seen);
        if let Some(place) = place(&assign.target) {
            let known = self.augmented(&assign.target, assign.op, &assign.value);
            self.assign(
                &place,
                Value {
                    known,
                    ignored: Vec::new(),
                },
            );
        }
    }

    fn delete(&mut self, statement: &'a StmtDelete) {
        for target in &statement.targets {
            if !target.is_name_expr() {
                visitor::walk_expr(self, target);
                self.raise(Raise::Seen);
            }
            if let Some(place) = place(target) {
                let known = if target.is_name_expr() {
                    Vec::new()
                } else {
                    vec![Held::Initial]
                };
                self.assign(
                    &place,
                    Value {
                        known,
                        ignored: Vec::new(),
                    },
                );
            }
        }
    }

    fn r#try(&mut self, statement: &'a StmtTry) {
        let cleans = !statement.finalbody.is_empty();
        if cleans {
            self.targets.push(Target::Finally(Finally::default()));
        }
        if !statement.handlers.is_empty() {
            self.targets.push(Target::Handlers(Handlers {
                catches_all: statement.handlers.iter().any(|handler| {
                    let ExceptHandler::ExceptHandler(handler) = handler;
                    handler.type_.is_none()
                }),
                ..Handlers::default()
            }));
        }
        self.visit_body(&statement.body);
        let handlers = if statement.handlers.is_empty() {
            None
        } else {
            self.targets.pop()
        };
        self.visit_body(&statement.orelse);
        let mut end = self.state.take();
        if let Some(Target::Handlers(entries)) = handlers {
            for handler in &statement.handlers {
                self.handler(handler, &entries);
                join(&mut end, self.state.take());
            }
        }
        self.set(end);
        if cleans && let Some(Target::Finally(entries)) = self.targets.pop() {
            self.clean(&statement.finalbody, entries);
        }
    }

    fn handler(&mut self, handler: &'a ExceptHandler, entries: &Handlers<'db>) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        let value_error = clause.type_.as_ref().is_none_or(|classes| {
            exceptions::caught(self.model, classes).any(|class| {
                matches!(
                    class,
                    Err(_) | Ok("ValueError" | "Exception" | "BaseException")
                )
            })
        });
        let mut entry = entries.any.clone();
        if value_error {
            join(&mut entry, entries.value_error.clone());
        }
        self.set(entry);
        if !runs(self.model, &clause.body) {
            if entries.unseen || value_error && entries.unseen_value_error {
                self.reject(
                    clause.range(),
                    "`except` clause that ty reports as unreachable",
                );
            }
            self.set(None);
            return;
        }
        if let Some(classes) = &clause.type_ {
            self.visit_expr(classes);
        }
        if let Some(name) = &clause.name {
            let ty = clause.inferred_type(self.model);
            self.store(name, ty.map_or(Held::Any, Held::Type));
        }
        self.visit_body(&clause.body);
        if let Some(name) = &clause.name {
            self.assign(name, Value::default());
        }
    }

    fn clean(&mut self, body: &'a [Stmt], entries: Finally<'db>) {
        let normal = self.state.take();
        let mut jumps = entries.raises.clone();
        for entry in [&entries.returns, &entries.breaks, &entries.continues] {
            join(&mut jumps, entry.clone());
        }
        // ty follows the jumps only if no path completes the other clauses.
        let mut entry = if normal.is_some() {
            ignored(jumps)
        } else {
            jumps
        };
        for raised in [
            &entries.raised,
            &entries.unseen,
            &entries.unseen_value_error,
        ] {
            join(&mut entry, ignored(raised.clone()));
        }
        if entry.is_none() {
            self.set(normal);
            self.visit_body(body);
            return;
        }
        join(&mut entry, normal.clone());
        if !runs(self.model, body) {
            self.reject(
                body[0].range(),
                "`finally` clause that only an exception reaches",
            );
            self.set(None);
            return;
        }
        self.set(entry);
        self.visit_body(body);

        // ty continues each jump with the types from before the clause.
        let end = self.state.take();
        let mut stored = Places::new(self.model);
        stored.visit_body(body);
        let leave = |entry: Option<State<'db>>| {
            let (mut state, end) = (entry?, end.as_ref()?);
            for (place, index) in &self.places.indexes {
                let base = place.split('[').next().unwrap_or_default();
                if [place.as_str(), base].iter().any(|place| {
                    stored
                        .indexes
                        .get(*place)
                        .is_some_and(|index| stored.uses[*index].stored)
                }) {
                    state[*index].clone_from(&end[*index]);
                    state[*index].ignore();
                }
            }
            Some(state)
        };
        let mut raised = entries.raised;
        join(&mut raised, entries.raises);
        let raised = [
            (Raise::Seen, leave(raised)),
            (Raise::Unseen, leave(entries.unseen)),
            (Raise::UnseenValueError, leave(entries.unseen_value_error)),
        ];
        let jumps = [
            (Jump::Return, leave(entries.returns)),
            (Jump::Break, leave(entries.breaks)),
            (Jump::Continue, leave(entries.continues)),
        ];
        for (raise, state) in raised {
            self.set(state);
            self.raise(raise);
        }
        for (jump, state) in jumps {
            if state.is_some() {
                self.set(state);
                self.jump(jump);
            }
        }
        self.set(normal);
        self.visit_body(body);
    }

    // Follow code that runs later, or not at all, in a scope with `names`.
    fn deferred(&mut self, names: Vec<&'a str>, visit: impl FnOnce(&mut Self)) {
        let state = self.state.clone();
        let targets = mem::take(&mut self.targets);
        let harmless = mem::replace(&mut self.harmless, false);
        self.hidden.push(names);
        visit(self);
        self.hidden.pop();
        self.harmless = harmless;
        self.targets = targets;
        self.set(state);
    }

    fn comprehension(&mut self, generators: &'a [Comprehension], elements: &[&'a Expr]) {
        let Some(first) = generators.first() else {
            return;
        };
        self.visit_expr(&first.iter);
        let names = generators
            .iter()
            .flat_map(|generator| targets(&generator.target))
            .collect();
        self.hidden.push(names);
        // An assignment expression can reach the next iteration.
        for _ in 0..2 {
            self.optional(|flow| {
                for (index, generator) in generators.iter().enumerate() {
                    if index > 0 {
                        flow.visit_expr(&generator.iter);
                    }
                    flow.raise(Raise::Seen);
                    generator.ifs.iter().for_each(|test| flow.visit_expr(test));
                }
                for element in elements {
                    flow.visit_expr(element);
                }
            });
        }
        self.hidden.pop();
    }

    fn function(&mut self, function: &'a StmtFunctionDef) {
        for decorator in &function.decorator_list {
            self.visit_decorator(decorator);
        }
        self.visit_parameters(&function.parameters);
        self.raise(Raise::Seen);
        let ty = function.inferred_type(self.model);
        self.store(&function.name, ty.map_or(Held::Any, Held::Type));
        let mut names: Vec<_> = function
            .body
            .iter()
            .flat_map(analysis::stored_names)
            .collect();
        names.extend(parameter_names(&function.parameters));
        self.deferred(names, |flow| flow.visit_body(&function.body));
    }

    fn formats(&mut self, element: &'a InterpolatedElement) {
        self.visit_expr(&element.expression);
        let spec = element.format_spec.as_deref();
        for nested in spec.iter().flat_map(|spec| spec.elements.interpolations()) {
            self.formats(nested);
        }
        let represented = element
            .expression
            .inferred_type(self.model)
            .and_then(|ty| self.represented(ty));
        match represented {
            Some(RustType::Bool | RustType::F64 | RustType::String | RustType::None)
                if spec.is_none() => {}
            // The limit on the digits of an integer.
            Some(RustType::Int) if spec.is_none() => self.raise(Raise::UnseenValueError),
            _ => self.raise(Raise::Unseen),
        }
    }

    // Hash the keys of a display.
    fn hashes(&mut self, keys: impl Iterator<Item = &'a Expr>) {
        for key in keys {
            let represented = key
                .inferred_type(self.model)
                .and_then(|ty| self.represented(ty));
            if !matches!(
                represented,
                Some(
                    RustType::Bool
                        | RustType::Int
                        | RustType::F64
                        | RustType::String
                        | RustType::None
                )
            ) {
                self.raise(Raise::Unseen);
            }
        }
    }

    fn operands(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(ExprName { id, .. }) => {
                if !self.hides(id) {
                    self.load(expr, id);
                }
            }
            Expr::BoolOp(operation) => {
                let mut operands = operation.values.iter();
                operands
                    .by_ref()
                    .take(1)
                    .for_each(|expr| self.visit_expr(expr));
                self.rest(operands.as_slice());
            }
            Expr::Compare(comparison) => {
                let mut operands = comparison.operands.iter();
                operands
                    .by_ref()
                    .take(2)
                    .for_each(|expr| self.visit_expr(expr));
                self.raise(Raise::Seen);
                self.rest(operands.as_slice());
            }
            Expr::If(conditional) => {
                self.visit_expr(&conditional.test);
                let start = self.state.clone();
                self.visit_expr(&conditional.body);
                let mut end = self.state.take();
                self.set(start);
                self.visit_expr(&conditional.orelse);
                join(&mut end, self.state.take());
                self.set(end);
            }
            Expr::Named(named) => {
                self.visit_expr(&named.value);
                self.target(&named.target);
            }
            Expr::Lambda(lambda) => {
                let parameters = lambda.parameters.as_deref();
                if let Some(parameters) = parameters {
                    self.visit_parameters(parameters);
                }
                let names = parameters.into_iter().flat_map(parameter_names).collect();
                self.deferred(names, |flow| flow.visit_expr(&lambda.body));
            }
            Expr::ListComp(comprehension) => {
                self.comprehension(&comprehension.generators, &[&comprehension.elt]);
            }
            Expr::SetComp(comprehension) => {
                self.comprehension(&comprehension.generators, &[&comprehension.elt]);
            }
            Expr::Generator(comprehension) => {
                self.comprehension(&comprehension.generators, &[&comprehension.elt]);
            }
            Expr::DictComp(comprehension) => {
                let elements: Vec<_> = comprehension
                    .key
                    .as_deref()
                    .into_iter()
                    .chain([&*comprehension.value])
                    .collect();
                self.comprehension(&comprehension.generators, &elements);
            }
            Expr::FString(string) => {
                for element in string.value.elements() {
                    if let InterpolatedStringElement::Interpolation(element) = element {
                        self.formats(element);
                    }
                }
            }
            Expr::Set(set) => {
                visitor::walk_expr(self, expr);
                self.hashes(set.elts.iter());
            }
            Expr::Dict(dict) => {
                visitor::walk_expr(self, expr);
                self.hashes(dict.iter_keys().flatten());
            }
            Expr::Subscript(_) => {
                visitor::walk_expr(self, expr);
                self.raise(Raise::Seen);
                if let Some(place) = place(expr)
                    && !self.hides(&place)
                {
                    self.load(expr, &place);
                }
            }
            _ => {
                visitor::walk_expr(self, expr);
                self.raise(Raise::Seen);
            }
        }
    }

    // Visit operands that the ones before them can skip.
    fn rest(&mut self, operands: &'a [Expr]) {
        if let [first, rest @ ..] = operands {
            self.optional(|flow| {
                flow.visit_expr(first);
                flow.raise(Raise::Seen);
                flow.rest(rest);
            });
        }
    }
}

impl<'a> Visitor<'a> for Flow<'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if self.state.is_none() {
            return;
        }
        if analysis::unreachable(self.model, stmt.range()) {
            self.set(None);
            return;
        }
        match stmt {
            Stmt::Try(statement) => self.r#try(statement),
            Stmt::While(statement) => self.r#while(statement),
            Stmt::For(statement) => self.r#for(statement),
            Stmt::If(statement) => self.r#if(statement),
            Stmt::Match(statement) => {
                self.visit_expr(&statement.subject);
                let mut end = None;
                for case in &statement.cases {
                    self.raise(Raise::Seen);
                    let skipped = self.state.clone();
                    self.visit_match_case(case);
                    join(&mut end, self.state.take());
                    self.set(skipped);
                }
                join(&mut end, self.state.take());
                self.set(end);
            }
            Stmt::Assert(statement) => {
                self.visit_expr(&statement.test);
                let passed = self.state.clone();
                statement
                    .msg
                    .iter()
                    .for_each(|message| self.visit_expr(message));
                self.raise(Raise::Seen);
                self.set(passed);
            }
            Stmt::Return(_) => {
                visitor::walk_stmt(self, stmt);
                self.jump(Jump::Return);
            }
            Stmt::Raise(_) => {
                visitor::walk_stmt(self, stmt);
                self.raise(Raise::Statement);
                self.set(None);
            }
            Stmt::Break(_) => self.jump(Jump::Break),
            Stmt::Continue(_) => self.jump(Jump::Continue),
            Stmt::Assign(assign) => {
                self.visit_expr(&assign.value);
                self.raise(Raise::Seen);
                assign.targets.iter().for_each(|target| self.target(target));
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.visit_expr(value);
                    self.target(&assign.target);
                }
            }
            Stmt::AugAssign(assign) => self.augment(assign),
            Stmt::Delete(statement) => self.delete(statement),
            Stmt::Expr(statement)
                if let Expr::Call(call) = statement.value.as_ref()
                    && analysis::builtin(self.model, &call.func, "print") =>
            {
                let harmless = mem::replace(&mut self.harmless, true);
                visitor::walk_arguments(self, &call.arguments);
                self.harmless = harmless;
                self.raise(Raise::Seen);
            }
            Stmt::FunctionDef(function) => self.function(function),
            Stmt::Import(_) | Stmt::ImportFrom(_) => {
                self.raise(Raise::Seen);
                visitor::walk_stmt(self, stmt);
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if self.state.is_none() {
            return;
        }
        let harmless = self.harmless;
        self.harmless = match expr {
            Expr::Name(_) => harmless,
            Expr::FString(_) => harmless || self.computes(expr),
            Expr::Subscript(_) => false,
            _ => self.computes(expr),
        };
        self.operands(expr);
        self.harmless = harmless;
    }

    fn visit_alias(&mut self, alias: &'a Alias) {
        let ty = alias.inferred_type(self.model);
        self.store(imported(alias), ty.map_or(Held::Any, Held::Type));
    }

    fn visit_annotation(&mut self, _: &'a Expr) {}
}

/// Report whether a clause can run, unless ty proves that nothing reaches it.
pub(crate) fn runs(model: &SemanticModel, clause: &[Stmt]) -> bool {
    clause
        .first()
        .is_some_and(|stmt| !analysis::unreachable(model, stmt.range()))
}

/// The bodies of the clauses that run before a `finally` clause.
pub(crate) fn clauses_before_finally(statement: &StmtTry) -> impl Iterator<Item = &[Stmt]> {
    let handlers = statement.handlers.iter().map(|handler| {
        let ExceptHandler::ExceptHandler(handler) = handler;
        &handler.body[..]
    });
    [&statement.body[..], &statement.orelse[..]]
        .into_iter()
        .chain(handlers)
}

// The names that the target of a comprehension binds.
fn targets(target: &Expr) -> Vec<&str> {
    match target {
        Expr::Name(name) => vec![name.id.as_str()],
        Expr::Tuple(tuple) => tuple.elts.iter().flat_map(targets).collect(),
        Expr::List(list) => list.elts.iter().flat_map(targets).collect(),
        Expr::Starred(starred) => targets(&starred.value),
        _ => Vec::new(),
    }
}

fn parameter_names(parameters: &Parameters) -> impl Iterator<Item = &str> {
    parameters.iter().map(|parameter| parameter.name().as_str())
}
