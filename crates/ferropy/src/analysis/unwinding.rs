//! Reject the reads around `try` and `with` statements whose types ty infers without a
//! path that ends a clause early.
//!
//! ty checks a `finally` clause once, with the types at the end of the clauses
//! before it, and does not see that formatting or hashing a value can raise.
//! From where such a path enters, a read is safe only if its type covers every
//! type that ty records for the variable in the scope, or only in the clauses
//! that the paths come from if nothing there stores the variable. The types come
//! from ty, so a read is accepted once ty follows the path.
//!
//! TODO: ty releases after 0.0.25 follow exceptions and jumps into `finally`
//! (<https://github.com/astral-sh/ruff/pull/24886>), but still ignore
//! exceptions from formatting and hashing. After the upgrade, handle `finally`
//! only in statements where `Raises` finds one. The tests in
//! `unwinding/tests.rs` that fail name what to change.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::{
    Alias, CmpOp, ExceptHandler, Expr, ExprList, ExprName, ExprSubscript, ExprTuple,
    InterpolatedStringElement, Operator, Parameters, Pattern, Stmt, StmtAugAssign, StmtFor,
    StmtTry, StmtWhile, StmtWith,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_core::{place::PlaceExpr, scope::FileScopeId, semantic_index, symbol::Symbol};
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type, UnionType},
};

use crate::{
    analysis::{self, aliases::InferredType, exceptions, flow, managers, rebinding::Rebound},
    library,
    rust_type::{self, ClassScope, RustType},
    syntax::Unsupported,
};

/// Report the reads and clauses in a scope that ty analyzes without a path
/// that ends a clause of a `try` statement or the body of a `with` statement
/// early.
pub(crate) fn unproven(
    model: &SemanticModel,
    classes: ClassScope,
    rebound: &Rebound,
    parameters: Option<&Parameters>,
    body: &[Stmt],
) -> Vec<(TextRange, Unsupported)> {
    let Some(end) = body.last().map(Ranged::end) else {
        return Vec::new();
    };
    let mut scope = Scope {
        model,
        classes,
        rebound,
        end,
        places: HashMap::new(),
        handlers: Vec::new(),
        regions: Vec::new(),
        jumps: Vec::new(),
        harmless: HashSet::new(),
        rejected: Vec::new(),
        outer_loop: None,
        nested: 0,
        aliases: false,
    };
    for parameter in parameters.into_iter().flat_map(Parameters::iter) {
        let parameter = parameter.as_parameter();
        let key = Key::new(model.scope(parameter.into()), parameter.name.as_str());
        scope.store(key, parameter.start(), parameter.inferred_type(model));
    }
    scope.visit_body(body);
    scope.finish()
}

// A variable, or the item or attribute that ty narrows like one.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    // The scope that binds it.
    scope: Option<FileScopeId>,
    // The `except` clause that binds and unbinds the variable, if the code is in
    // one. Each such clause has a variable of its own.
    handler: Option<TextRange>,
    name: String,
}

impl Key {
    fn new(scope: Option<FileScopeId>, name: impl Into<String>) -> Self {
        Self {
            scope,
            handler: None,
            name: name.into(),
        }
    }
}

#[derive(Default)]
struct Place<'db> {
    // Whether the scope itself uses it, and not only one nested in it.
    used: bool,
    // The types that ty records for it.
    types: Vec<Type<'db>>,
    // Whether it can hold a value that `types` does not cover.
    unknown: bool,
    augmented: bool,
    stores: Vec<TextSize>,
    reads: Vec<Read<'db>>,
}

struct Read<'db> {
    range: TextRange,
    ty: Type<'db>,
    // Whether the code around it depends only on the representation.
    harmless: bool,
    // Whether a scope nested in this one reads it.
    nested: bool,
    // Whether code assigns the result of a test or a call that contains it. ty
    // narrows the variable where code later tests the name of that result.
    aliased: bool,
}

// Code that a path ty ignores can reach.
struct Region {
    range: TextRange,
    // Where all of those paths enter.
    entry: Option<Entry>,
    // A `finally` clause, or earlier `except*` clauses, that the paths leave.
    // Unless a `finally` clause jumps, ty ignores only what they store.
    left: Option<TextRange>,
    // Where an `except*` clause reads the variables that it has stored itself.
    // `None` for the other regions.
    fresh: Option<Vec<(String, TextRange)>>,
    // Whether the manager of a `with` statement opens the paths.
    suppressed: bool,
}

impl Region {
    // Where the paths come from.
    fn source(&self) -> Option<TextRange> {
        self.left.or(self.entry.as_ref().map(|entry| entry.before))
    }

    // Report whether the region has always stored the variable of `key` where
    // `read` reads it. A nested scope can read it at another time.
    fn stored(&self, key: &Key, read: &Read) -> bool {
        !read.nested
            && self.fresh.iter().flatten().any(|(name, range)| {
                range.contains_range(read.range) && key.name.split(['[', '.']).next() == Some(name)
            })
    }
}

// The clauses that paths enter. A read there that covers every type that a
// path can bring shows that ty enters with every type too.
struct Entry {
    clauses: TextRange,
    // The clauses that the paths come from.
    before: TextRange,
}

struct Scope<'a, 'db> {
    model: &'a SemanticModel<'db>,
    classes: ClassScope<'a>,
    rebound: &'a Rebound,
    end: TextSize,
    places: HashMap<Key, Place<'db>>,
    // The variables of the `except` clauses around the code.
    handlers: Vec<Key>,
    regions: Vec<Region>,
    // The `break` and `continue` statements.
    jumps: Vec<TextSize>,
    // The expressions whose type the code around them does not depend on.
    harmless: HashSet<TextRange>,
    rejected: Vec<(TextRange, Unsupported)>,
    outer_loop: Option<TextSize>,
    nested: usize,
    // Whether the code assigns a result that ty narrows by.
    aliases: bool,
}

impl<'db> Scope<'_, 'db> {
    fn finish(mut self) -> Vec<(TextRange, Unsupported)> {
        for (key, place) in &self.places {
            let stores = self.stores(key);
            let regions: Vec<_> = self
                .regions
                .iter()
                .filter(|region| {
                    // A path into the clause binds its variable again.
                    let clause = key.handler.zip(region.source());
                    clause.is_none_or(|(clause, source)| clause.contains_range(source))
                })
                .filter(|region| self.reaches(region, place, &stores))
                .collect();
            for read in &place.reads {
                let mut regions = regions
                    .iter()
                    .filter(|region| {
                        region.range.contains_range(read.range) && !region.stored(key, read)
                    })
                    .peekable();
                if regions.peek().is_some() && !self.covers(place, read.ty, read.harmless) {
                    let regions: Vec<_> = regions.collect();
                    let cause = if regions.iter().all(|region| region.fresh.is_some()) {
                        "an earlier `except*` clause"
                    } else if regions.iter().all(|region| region.suppressed) {
                        "a `with` statement that ends early"
                    } else {
                        "a `try` statement that ends early"
                    };
                    let construct = format!(
                        "reading `{}` where {cause} can leave another type",
                        key.name.split('[').next().unwrap_or_default()
                    );
                    self.rejected
                        .push((read.range, Unsupported::new(construct, true)));
                }
            }
        }
        self.rejected
            .sort_by_key(|(range, _)| (range.start(), range.end()));
        self.rejected
    }

    // Where the scope stores the place, or a variable, an item or an attribute
    // that holds it.
    fn stores(&self, key: &Key) -> Vec<TextSize> {
        self.places
            .iter()
            .filter(|(base, _)| {
                (base.scope, base.handler) == (key.scope, key.handler)
                    && key
                        .name
                        .strip_prefix(base.name.as_str())
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['[', '.']))
            })
            .flat_map(|(_, place)| place.stores.iter().copied())
            .collect()
    }

    // Report whether ty misses a type of `place`, which `stores` change, in
    // `region`.
    fn reaches(&self, region: &Region, place: &Place<'db>, stores: &[TextSize]) -> bool {
        let within = |range: TextRange, positions: &[TextSize]| {
            positions.iter().any(|position| range.contains(*position))
        };
        let aliased = place.reads.iter().any(|read| read.aliased);
        let enters = |entry: &Entry| {
            place.reads.iter().any(|read| {
                !read.nested
                    && entry.clauses.contains_range(read.range)
                    && if aliased || within(entry.before, stores) {
                        self.covers(place, read.ty, false)
                    } else {
                        self.covers_reads(place, read.ty, entry.before)
                    }
            })
        };
        place.used
            && region.left.is_none_or(|left| {
                within(left, stores) || region.fresh.is_none() && within(left, &self.jumps)
            })
            && (within(region.range, stores) || !region.entry.as_ref().is_some_and(enters))
    }

    // Report whether `ty` covers what `place` holds anywhere in `range`, which
    // does not store it. Without an alias, only a test that reads the place can
    // narrow it there, and that read has the type from before the test. A test
    // of a base can also narrow an item or an attribute, but reading either
    // reads the base, which has its own check.
    fn covers_reads(&self, place: &Place<'db>, ty: Type<'db>, range: TextRange) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        place
            .reads
            .iter()
            .filter(|read| range.contains_range(read.range))
            .all(|read| read.ty.is_assignable_to(db, &environment, ty))
    }

    // Report whether `ty` covers every value that `place` can hold.
    fn covers(&self, place: &Place<'db>, ty: Type<'db>, harmless: bool) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let represented = harmless
            .then(|| represented(self.model, self.classes, ty))
            .flatten();
        let covers = |other: Type<'db>| {
            other.is_assignable_to(db, &environment, ty)
                || represented.is_some()
                    && self::represented(self.model, self.classes, other) == represented
        };
        !place.unknown
            && place.types.iter().copied().all(covers)
            // A literal type does not cover the result of an operation.
            && (!place.augmented || self.numbers_and_text().into_iter().any(covers))
    }

    // The type of what `item`, which a list or a dict holds, can be. Another
    // container among the members of a union makes it unknown.
    fn item_type(&self, item: &ExprSubscript) -> Option<Type<'db>> {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let container = item.value.inferred_type(self.model)?;
        let items: Option<Vec<_>> = rust_type::elements(db, container)
            .into_iter()
            .map(|container| {
                [KnownClass::List, KnownClass::Dict]
                    .into_iter()
                    .find_map(|class| rust_type::specialization(db, &environment, container, class))
                    .and_then(|specialization| specialization.types(db).last().copied())
            })
            .collect();
        Some(UnionType::from_elements(db, &environment, items?))
    }

    fn numbers_and_text(&self) -> [Type<'db>; 3] {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        [KnownClass::Int, KnownClass::Float, KnownClass::Str]
            .map(|class| class.to_instance(db, &environment))
    }

    // Report whether `operation` has a type that ty did not compute from the
    // literal types of its operands.
    fn computed(&self, operation: &Expr) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let boolean = KnownClass::Bool.to_instance(db, &environment);
        operation.inferred_type(self.model).is_some_and(|ty| {
            self.numbers_and_text()
                .into_iter()
                .chain([boolean])
                .any(|class| class.is_assignable_to(db, &environment, ty))
        })
    }

    // Report whether `expr` is an object of a class that the program defines.
    fn object(&self, expr: &Expr) -> bool {
        expr.inferred_type(self.model)
            .and_then(|ty| represented(self.model, self.classes, ty))
            .is_some_and(|ty| ty.receivers().is_some())
    }

    // Report whether evaluating `expr` can run a method of an object of the
    // program: `expr` is such an object, an item of one, or an item whose
    // index or slice bound is one, which runs its `__index__`.
    fn runs_method(&self, expr: &Expr) -> bool {
        let Expr::Subscript(subscript) = expr else {
            return self.object(expr) || self.converts_object(expr);
        };
        self.object(expr)
            || self.object(&subscript.value)
            || self.object(&subscript.slice)
            || matches!(subscript.slice.as_ref(), Expr::Slice(slice)
                if [&slice.lower, &slice.upper, &slice.step]
                    .into_iter()
                    .flatten()
                    .any(|bound| self.object(bound)))
    }

    // Report whether `expr` runs a method of an object of the program as a
    // conversion: `int`, `float`, `round` or `format` of an object, or an
    // f-string that formats an object.
    fn converts_object(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Call(call) => {
                let converts = [
                    "int", "float", "round", "format", "chr", "bin", "oct", "hex", "ascii",
                ]
                    .iter()
                    .any(|name| analysis::builtin(self.model, &call.func, name))
                    && call
                        .arguments
                        .args
                        .first()
                        .is_some_and(|arg| self.object(arg));
                // A function of a listed module converts a value that is not a
                // scalar, as `float` does, and a starred one may hold objects.
                converts
                    || library::standard_callee(self.model, &call.func)
                        && call
                            .arguments
                            .args
                            .iter()
                            .chain(call.arguments.keywords.iter().map(|keyword| &keyword.value))
                            .any(|arg| !self.scalar(arg))
            }
            Expr::FString(string) => string
                .value
                .elements()
                .filter_map(|element| element.as_interpolation())
                .any(|field| self.object(&field.expression)),
            _ => false,
        }
    }

    // Report whether `expr` is a value that a conversion reads without a
    // method: an `int`, `float`, `complex`, `bool`, `str`, `bytes` or `None`.
    fn scalar(&self, expr: &Expr) -> bool {
        !expr.is_starred_expr()
            && expr
                .inferred_type(self.model)
                .and_then(|ty| represented(self.model, self.classes, ty))
                .is_some_and(|ty| {
                    matches!(
                        ty,
                        RustType::Bool
                            | RustType::Int
                            | RustType::F64
                            | RustType::Complex
                            | RustType::String
                            | RustType::Bytes
                            | RustType::None
                    )
                })
    }

    fn place(&mut self, key: Key) -> &mut Place<'db> {
        let place = self.places.entry(key).or_default();
        place.used |= self.nested == 0;
        place
    }

    fn store(&mut self, key: Key, position: TextSize, ty: Option<Type<'db>>) {
        let place = self.place(key);
        place.stores.push(position);
        place.unknown |= ty.is_none();
        place.types.extend(ty);
    }

    // The scope that binds `name`, or `None` for a builtin.
    fn binding_scope(&self, name: &ExprName) -> Option<FileScopeId> {
        let index = semantic_index(self.model.db(), self.model.program_file());
        self.model
            .ancestor_scopes(name.into())
            .map(|(scope, _)| scope)
            .find(|scope| {
                index
                    .place_table(*scope)
                    .symbol_by_name(&name.id)
                    .is_some_and(Symbol::is_local)
            })
    }

    fn key(&self, expr: &Expr) -> Option<Key> {
        let place = PlaceExpr::try_from_expr(expr)?;
        let mut base = expr;
        loop {
            base = match base {
                Expr::Name(name) => {
                    let variable = Key::new(self.binding_scope(name), name.id.as_str());
                    return Some(Key {
                        name: place.to_string(),
                        ..self.current(variable)
                    });
                }
                Expr::Subscript(subscript) => &subscript.value,
                Expr::Attribute(attribute) => &attribute.value,
                _ => return None,
            }
        }
    }

    // The variable as the innermost `except` clause around the code binds it.
    fn current(&self, variable: Key) -> Key {
        let handlers = self.handlers.iter().rev();
        let mut handlers = handlers
            .filter(|handler| (handler.scope, &handler.name) == (variable.scope, &variable.name));
        handlers.next().cloned().unwrap_or(variable)
    }

    fn read(&mut self, key: Key, expr: &Expr, harmless: bool) {
        if let Some(ty) = expr.inferred_type(self.model) {
            let nested = self.nested > 0;
            let aliased = self.aliases;
            let place = self.place(key);
            place.types.push(ty);
            place.reads.push(Read {
                range: expr.range(),
                ty,
                harmless,
                nested,
                aliased,
            });
        }
    }

    // TODO: ty records only the type that an augmented assignment reads. Delete
    // this method once ty records the type that it stores.
    fn augment(&mut self, assign: &StmtAugAssign) {
        let Some(key) = self.key(&assign.target) else {
            return;
        };
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let value = assign.value.inferred_type(self.model);
        self.read(key.clone(), &assign.target, true);
        // These objects change in place, so the variable keeps its type.
        if let Some(RustType::List | RustType::Dict | RustType::Set) = assign
            .target
            .inferred_type(self.model)
            .and_then(|ty| represented(self.model, self.classes, ty))
        {
            return;
        }
        // An object runs a method that can return any type, so the variable
        // may hold a value of a type that ty does not record. An item of an
        // object runs `__getitem__` and `__setitem__`.
        let object = self.runs_method(&assign.target) || self.runs_method(&assign.value);
        let place = self.place(key);
        place.augmented = true;
        place.unknown |= value.is_none() || object;
        place.types.extend(value);
        if matches!(assign.op, Operator::Div | Operator::Pow) {
            place
                .types
                .push(KnownClass::Float.to_instance(db, &environment));
        }
    }

    fn r#try(&mut self, statement: &StmtTry) {
        let start = self.outer_loop;
        if statement.is_star {
            // TODO: ty takes `except*` clauses for alternatives, although each
            // can run after the ones before it. Delete these regions once a
            // clause starts with the types that the earlier ones leave.
            for clauses in statement.handlers.windows(2) {
                let ExceptHandler::ExceptHandler(clause) = &clauses[1];
                let mut fresh = Vec::new();
                stored(&clause.body, &mut fresh);
                self.regions.push(Region {
                    range: clause.range,
                    entry: None,
                    left: Some(TextRange::new(
                        statement.handlers[0].start(),
                        clauses[0].end(),
                    )),
                    fresh: Some(fresh),
                    suppressed: false,
                });
            }
        }
        if let [first, .., last] | [first @ last] = &statement.handlers[..] {
            let raises = Raises::within(self.model, self.classes, self.rebound, &statement.body);
            let mut ignored = false;
            for ExceptHandler::ExceptHandler(handler) in &statement.handlers {
                let classes = handler.type_.as_deref();
                if raises.any
                    || raises.value_error && self.catches(classes, &["ValueError"])
                    || raises.name_error
                        && self.catches(classes, &["NameError", "UnboundLocalError"])
                {
                    ignored = true;
                    if !flow::runs(self.model, &handler.body) {
                        self.reject(
                            handler.range,
                            "`except` clause that ty reports as unreachable",
                        );
                    }
                }
            }
            if ignored {
                self.regions.push(Region {
                    range: TextRange::new(start.unwrap_or(first.start()), self.end),
                    entry: Some(Entry {
                        clauses: TextRange::new(first.start(), last.end()),
                        before: TextRange::new(statement.start(), first.start()),
                    }),
                    left: None,
                    fresh: None,
                    suppressed: false,
                });
            }
        }
        if let [first, .., last] | [first @ last] = &statement.finalbody[..] {
            if !flow::runs(self.model, &statement.finalbody) {
                self.reject(
                    first.range(),
                    "`finally` clause that only an exception reaches",
                );
            }
            let clause = TextRange::new(first.start(), last.end());
            self.regions.push(Region {
                range: clause,
                entry: Some(Entry {
                    clauses: clause,
                    before: TextRange::new(statement.start(), clause.start()),
                }),
                left: None,
                fresh: None,
                suppressed: false,
            });
            if let Some(start) = start {
                self.regions.push(Region {
                    range: TextRange::new(start, self.end),
                    entry: None,
                    left: Some(clause),
                    fresh: None,
                    suppressed: false,
                });
            }
        }
    }

    // The code after a `with` statement whose manager can suppress an exception
    // that ty does not see.
    fn with(&mut self, statement: &StmtWith) {
        let mut items = statement.items.iter().skip_while(|item| {
            !managers::suppresses(self.model, &item.context_expr, statement.is_async)
        });
        let Some(first) = items.next() else {
            return;
        };
        let mut raises = Raises::within(self.model, self.classes, self.rebound, &statement.body);
        // The first manager that suppresses also covers its own target and the
        // managers after it.
        if let Some(target) = &first.optional_vars {
            raises.visit_expr(target);
        }
        for item in items {
            raises.visit_with_item(item);
        }
        if raises.any || raises.value_error || raises.name_error {
            self.regions.push(Region {
                range: TextRange::new(self.outer_loop.unwrap_or(statement.end()), self.end),
                entry: Some(Entry {
                    clauses: TextRange::new(statement.end(), self.end),
                    before: statement.range(),
                }),
                left: None,
                fresh: None,
                suppressed: true,
            });
        }
    }

    // Report whether a clause catches one of the built-in `errors`.
    fn catches(&self, classes: Option<&Expr>, errors: &[&str]) -> bool {
        classes.is_none_or(|classes| {
            exceptions::named(classes).iter().any(|class| {
                let Some(ty @ Type::ClassLiteral(_)) = class.inferred_type(self.model) else {
                    return true;
                };
                // A class of the program does not catch a built-in one.
                exceptions::line(self.model, ty).is_some_and(|line| {
                    matches!(line[0], "Exception" | "BaseException") || errors.contains(&line[0])
                })
            })
        })
    }

    fn reject(&mut self, range: TextRange, construct: &str) {
        self.rejected
            .push((range, Unsupported::new(construct, true)));
    }
}

impl<'a> Visitor<'a> for Scope<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        let outer_loop = self.outer_loop;
        let assigned = match stmt {
            Stmt::Assign(assign) => Some(&*assign.value),
            Stmt::AnnAssign(assign) => assign.value.as_deref(),
            _ => None,
        };
        self.aliases = matches!(
            assigned,
            Some(
                Expr::Compare(_) | Expr::Call(_) | Expr::BoolOp(_) | Expr::UnaryOp(_) | Expr::If(_)
            )
        );
        match stmt {
            Stmt::Break(_) | Stmt::Continue(_) => self.jumps.push(stmt.start()),
            Stmt::For(_) | Stmt::While(_) => {
                self.outer_loop = outer_loop.or(Some(stmt.start()));
            }
            // The gate checks the body of a nested function on its own.
            Stmt::Try(statement) if self.nested == 0 => {
                self.r#try(statement);
            }
            Stmt::With(statement) if self.nested == 0 => {
                self.with(statement);
            }
            Stmt::AugAssign(assign) => self.augment(assign),
            Stmt::FunctionDef(function) => {
                let key = Key::new(self.model.scope(function.into()), function.name.as_str());
                self.store(
                    self.current(key),
                    function.start(),
                    function.inferred_type(self.model),
                );
                self.nested += 1;
                visitor::walk_stmt(self, stmt);
                self.nested -= 1;
                return;
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        self.outer_loop = outer_loop;
        self.aliases = false;
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        let context = match expr {
            Expr::Name(name) => Some(name.ctx),
            Expr::Subscript(subscript) => Some(subscript.ctx),
            Expr::Attribute(attribute) => Some(attribute.ctx),
            _ => None,
        };
        if let Some(context) = context
            && let Some(key) = self.key(expr)
        {
            if context.is_load() {
                let harmless = self.harmless.contains(&expr.range());
                self.read(key, expr, harmless);
            } else {
                // The value from before the store has the attribute's declared
                // type.
                let ty = match expr {
                    Expr::Name(_) => expr.inferred_type(self.model),
                    Expr::Attribute(attribute) => analysis::attribute_type(self.model, attribute),
                    Expr::Subscript(subscript) => self.item_type(subscript),
                    _ => None,
                };
                // ty does not narrow a property that the code assigns.
                if !matches!(ty, Some(Type::PropertyInstance(_))) {
                    self.store(key, expr.start(), ty);
                }
            }
        }
        match expr {
            Expr::Call(call) if analysis::builtin(self.model, &call.func, "print") => {
                self.harmless
                    .extend(call.arguments.args.iter().map(Ranged::range));
            }
            // An object operand, or an item of one, runs the method of its
            // class, which receives the other operand and depends on its type.
            Expr::BinOp(operation)
                if self.computed(expr)
                    && !self.runs_method(&operation.left)
                    && !self.runs_method(&operation.right) =>
            {
                self.harmless
                    .extend([operation.left.range(), operation.right.range()]);
            }
            // An object operand, or an item of one, runs `__eq__` or an ordering
            // method of its class.
            Expr::Compare(comparison)
                if self.computed(expr)
                    && !comparison
                        .operands
                        .iter()
                        .any(|operand| self.runs_method(operand)) =>
            {
                // ty narrows an operand of these kinds, or the argument of a
                // call, by the literal type of the other operand. An ordering
                // narrows only the argument of `len`.
                let ordering = comparison
                    .ops
                    .iter()
                    .all(|op| matches!(op, CmpOp::Lt | CmpOp::LtE | CmpOp::Gt | CmpOp::GtE));
                let narrowed = |operand: &Expr| match operand {
                    Expr::Call(_) | Expr::Named(_) => true,
                    Expr::Name(_) | Expr::Attribute(_) | Expr::Subscript(_) => !ordering,
                    _ => false,
                };
                let operands = &comparison.operands;
                for (index, operand) in operands.iter().enumerate() {
                    let mut others = operands.iter().enumerate();
                    if others.all(|(other, operand)| other == index || !narrowed(operand)) {
                        self.harmless.insert(operand.range());
                    }
                }
            }
            Expr::FString(string) if self.computed(expr) => {
                let fields: Vec<_> = string
                    .value
                    .elements()
                    .filter_map(|element| element.as_interpolation())
                    .filter(|field| !self.runs_method(&field.expression))
                    .map(|field| field.expression.range())
                    .collect();
                self.harmless.extend(fields);
            }
            _ => {}
        }
        let nests = matches!(
            expr,
            Expr::Lambda(_)
                | Expr::ListComp(_)
                | Expr::SetComp(_)
                | Expr::DictComp(_)
                | Expr::Generator(_)
        );
        self.nested += usize::from(nests);
        visitor::walk_expr(self, expr);
        self.nested -= usize::from(nests);
    }

    fn visit_alias(&mut self, alias: &'a Alias) {
        // The gate rejects `import *`, which has no definition of its own.
        if alias.name.id == "*" {
            return;
        }
        let (db, file) = (self.model.db(), self.model.program_file());
        let definition = semantic_index(db, file).expect_single_definition(db, alias);
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        let name = name.split('.').next().unwrap_or_default().to_owned();
        let key = Key::new(Some(definition.scope(db).file_scope_id(db)), name);
        self.store(
            self.current(key),
            alias.start(),
            alias.inferred_type(self.model),
        );
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        if let Some(name) = &clause.name {
            let (db, file) = (self.model.db(), self.model.program_file());
            let definition = semantic_index(db, file).expect_single_definition(db, clause);
            let scope = Some(definition.scope(db).file_scope_id(db));
            let key = Key {
                handler: Some(clause.range),
                ..Key::new(scope, name.as_str())
            };
            self.store(key.clone(), name.start(), clause.inferred_type(self.model));
            self.handlers.push(key);
        }
        visitor::walk_except_handler(self, handler);
        if clause.name.is_some() {
            self.handlers.pop();
        }
    }

    // ty records no type for a captured name.
    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        if let Some(name) = pattern.capture_name() {
            let (db, file) = (self.model.db(), self.model.program_file());
            let definition = semantic_index(db, file).expect_single_definition(db, name);
            let scope = Some(definition.scope(db).file_scope_id(db));
            let key = self.current(Key::new(scope, name.as_str()));
            self.store(key, name.start(), None);
        }
        visitor::walk_pattern(self, pattern);
    }

    fn visit_annotation(&mut self, _: &'a Expr) {}
}

// Collect the variables that the statements of `body` store on every path, each
// with the code that runs only after its store.
fn stored(body: &[Stmt], fresh: &mut Vec<(String, TextRange)>) {
    let Some(last) = body.last() else {
        return;
    };
    let mut store = |target: &Expr, range: TextRange| {
        fresh.extend(
            names(target)
                .into_iter()
                .map(|name| (name.to_owned(), range)),
        );
    };
    for stmt in body {
        let after = TextRange::new(stmt.end(), last.end());
        match stmt {
            Stmt::Assign(assign) => assign
                .targets
                .iter()
                .for_each(|target| store(target, after)),
            Stmt::AnnAssign(assign) if assign.value.is_some() => store(&assign.target, after),
            // The loop can end before it stores its target.
            Stmt::For(repeat) => {
                if let [first, .., last] | [first @ last] = &repeat.body[..] {
                    store(&repeat.target, TextRange::new(first.start(), last.end()));
                }
            }
            _ => {}
        }
    }
    for stmt in body {
        let blocks = match stmt {
            Stmt::For(StmtFor { body, orelse, .. })
            | Stmt::While(StmtWhile { body, orelse, .. }) => {
                vec![&body[..], &orelse[..]]
            }
            _ => flow::blocks(stmt),
        };
        for block in blocks {
            stored(block, fresh);
        }
    }
}

// The variables that storing to `target` binds.
fn names(target: &Expr) -> Vec<&str> {
    match target {
        Expr::Name(name) => vec![name.id.as_str()],
        Expr::Starred(starred) => names(&starred.value),
        Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
            elts.iter().flat_map(names).collect()
        }
        _ => Vec::new(),
    }
}

// The exceptions that ty ignores, such as those from formatting and hashing.
// TODO: Delete each case once ty sees its exception.
struct Raises<'a, 'db> {
    model: &'a SemanticModel<'db>,
    classes: ClassScope<'a>,
    rebound: &'a Rebound,
    any: bool,
    // Formatting a long `int` raises only `ValueError`.
    value_error: bool,
    // A read or `del` of a name that a function deleted raises only
    // `NameError` or its subclass `UnboundLocalError`.
    name_error: bool,
}

impl<'a, 'db> Raises<'a, 'db> {
    fn within(
        model: &'a SemanticModel<'db>,
        classes: ClassScope<'a>,
        rebound: &'a Rebound,
        body: &[Stmt],
    ) -> Self {
        let mut raises = Self {
            model,
            classes,
            rebound,
            any: false,
            value_error: false,
            name_error: false,
        };
        raises.visit_body(body);
        raises
    }

    fn represented(&self, expr: &Expr) -> Option<RustType> {
        represented(self.model, self.classes, expr.inferred_type(self.model)?)
    }

    fn hash(&mut self, key: &Expr) {
        self.any |= !matches!(
            self.represented(key),
            Some(
                RustType::Bool | RustType::Int | RustType::F64 | RustType::String | RustType::None
            )
        );
    }
}

impl<'a> Visitor<'a> for Raises<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        // What raises in a `finally` clause raises on the ignored paths too.
        self.any |= matches!(stmt, Stmt::Try(clauses) if !clauses.finalbody.is_empty());
        // Only a call runs the body of a function, and ty follows calls.
        if let Stmt::FunctionDef(def) = stmt {
            for decorator in &def.decorator_list {
                self.visit_expr(&decorator.expression);
            }
            self.visit_parameters(&def.parameters);
            if let Some(returns) = &def.returns {
                self.visit_annotation(returns);
            }
            return;
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_interpolated_string_element(&mut self, element: &'a InterpolatedStringElement) {
        if let InterpolatedStringElement::Interpolation(field) = element {
            match self.represented(&field.expression) {
                _ if field.format_spec.is_some() => self.any = true,
                Some(RustType::Bool | RustType::F64 | RustType::String | RustType::None) => {}
                Some(RustType::Int) => self.value_error = true,
                _ => self.any = true,
            }
        }
        visitor::walk_interpolated_string_element(self, element);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Set(set) => set.elts.iter().for_each(|key| self.hash(key)),
            Expr::Dict(dict) => dict.iter_keys().flatten().for_each(|key| self.hash(key)),
            Expr::Lambda(lambda) => {
                if let Some(parameters) = &lambda.parameters {
                    self.visit_parameters(parameters);
                }
                return;
            }
            Expr::Name(name) if !name.ctx.is_store() => {
                self.name_error |= self.rebound.can_be_deleted(self.model, name);
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

fn represented<'db>(
    model: &SemanticModel<'db>,
    classes: ClassScope,
    ty: Type<'db>,
) -> Option<RustType> {
    rust_type::to_rust_type(model.db(), &model.program_environment(), classes, ty).ok()
}

#[cfg(test)]
mod tests;
