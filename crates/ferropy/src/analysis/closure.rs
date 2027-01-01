//! Names a nested function, a generator expression or a lambda reads from the
//! scopes that enclose it.

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    AnyParameterRef, ExceptHandler, ExceptHandlerExceptHandler, Expr, ExprContext, ExprGenerator,
    ExprLambda, ExprName, Parameters, Pattern, Stmt, StmtAugAssign, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_core::{
    definition::DefinitionKind,
    place::ScopedPlaceId,
    scope::{NodeWithScopeKind, NodeWithScopeRef, ScopeKind},
    semantic_index,
};
use ty_python_semantic::SemanticModel;

use super::{named, rebinding::Rebound};

/// A name that a nested function reads or rebinds from a function around it.
pub(crate) struct Free<'a> {
    /// The first use of the name in the nested function.
    pub(crate) name: &'a ExprName,
    /// The range of the enclosing function that binds the name, or `None`
    /// for the module.
    pub(crate) binder: Option<TextRange>,
    /// The targets of every binding of the name in that function and, through
    /// `nonlocal`, in the functions nested in it.
    pub(crate) bindings: Vec<TextRange>,
    /// Whether a function nested in that function rebinds the name, in one
    /// of `bindings`.
    pub(crate) rebound: bool,
}

/// The names `def` and the functions nested in it read or rebind from the
/// functions around it, in the order it first uses them.
pub(crate) fn free_names<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    def: &'a StmtFunctionDef,
) -> Vec<Free<'a>> {
    let mut loads = Loads(Vec::new());
    loads.visit_body(&def.body);
    reads(model, parsed, def.range(), loads.0, false)
}

/// The first read of each name that a generator expression reads from the
/// functions or the module around it after it evaluates its first iterable.
pub(crate) fn generator_reads<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    generator: &'a ExprGenerator,
) -> Vec<&'a ExprName> {
    let names = generator_free_names(model, parsed, generator, true);
    names.into_iter().map(|free| free.name).collect()
}

// The names a generator expression reads after it evaluates its first
// iterable, from the functions around it, or also from the module when
// `module` is set, in the order it first reads them.
fn generator_free_names<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    generator: &'a ExprGenerator,
    module: bool,
) -> Vec<Free<'a>> {
    reads(
        model,
        parsed,
        generator.range(),
        lazy_loads(generator),
        module,
    )
}

// The names a generator expression reads after it evaluates its first
// iterable, including the lazy parts of generators inside that iterable.
fn lazy_loads(generator: &ExprGenerator) -> Vec<&ExprName> {
    let mut loads = Loads(Vec::new());
    collect_lazy(generator, &mut loads);
    loads.0
}

fn collect_lazy<'a>(generator: &'a ExprGenerator, loads: &mut Loads<'a>) {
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
            collect_lazy(generator, self.0);
        } else {
            visitor::walk_expr(self, expr);
        }
    }
}

/// The first read in the body of `lambda` of a variable around it that does
/// not surely hold, whenever the body runs, the value that it holds where the
/// lambda is. A lambda in a function reads module variables as the function
/// does, so those count only for a lambda in module code.
pub(crate) fn unfixed<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    lambda: &'a ExprLambda,
) -> Option<&'a ExprName> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let scope = index.try_node_scope(NodeWithScopeRef::Lambda(lambda))?;
    let functions: Vec<&StmtFunctionDef> = index
        .ancestor_scopes(scope)
        .filter_map(|(_, outer)| outer.node().as_function())
        .map(|def| def.node(parsed))
        .collect();
    let lambdas: Vec<&ExprLambda> = index
        .ancestor_scopes(scope)
        .filter_map(|(_, outer)| match outer.node() {
            NodeWithScopeKind::Lambda(lambda) => Some(lambda.node(parsed)),
            _ => None,
        })
        .collect();
    let mut loads = Loads(Vec::new());
    loads.visit_expr(&lambda.body);
    reads(
        model,
        parsed,
        lambda.range(),
        loads.0,
        functions.is_empty() && lambdas.is_empty(),
    )
    .into_iter()
    .find(|free| {
        if let Some(outer) = lambdas
            .iter()
            .find(|outer| Some(outer.range()) == free.binder)
        {
            return free.rebound
                || !matches!(free.bindings.as_slice(), [binding] if fixed_in_lambda(outer, lambda.start(), *binding));
        }
        let outer = functions
            .iter()
            .find(|outer| Some(outer.range()) == free.binder);
        let parameters = outer.map(|outer| &*outer.parameters);
        let body = outer.map_or(parsed.suite().as_slice(), |outer| &outer.body);
        free.rebound
            || deletes(body, &free.name.id)
            || !matches!(free.bindings.as_slice(),
            [binding] if runs_before(parameters, body, lambda.start(), *binding))
    })
    .map(|free| free.name)
}

// Report whether `binding` in `outer` runs once before `at`.
fn fixed_in_lambda(outer: &ExprLambda, at: TextSize, binding: TextRange) -> bool {
    struct InComprehension {
        target: TextRange,
        depth: usize,
        inside: bool,
    }
    impl<'a> Visitor<'a> for InComprehension {
        fn visit_expr(&mut self, expr: &'a Expr) {
            if expr.range() == self.target {
                self.inside |= self.depth > 0;
                return;
            }
            match expr {
                Expr::ListComp(_) | Expr::SetComp(_) | Expr::DictComp(_) | Expr::Generator(_) => {
                    self.depth += 1;
                    visitor::walk_expr(self, expr);
                    self.depth -= 1;
                }
                Expr::Lambda(_) => {}
                _ => visitor::walk_expr(self, expr),
            }
        }
    }
    if outer
        .parameters
        .as_deref()
        .is_some_and(|parameters| parameters.range().contains_range(binding))
    {
        return true;
    }
    if binding.end() > at {
        return false;
    }
    let mut check = InComprehension {
        target: binding,
        depth: 0,
        inside: false,
    };
    check.visit_expr(&outer.body);
    !check.inside
}

/// A variable that a generator reads from the function or module around it,
/// which the scope can bind or delete after it creates the generator. The
/// generator reads it at its value when it runs, so the scope shares it with
/// the generator.
pub(crate) struct Shared<'a, 'ast> {
    /// The generator's reads of the variable, in source order.
    pub(crate) reads: Vec<&'a ExprName>,
    /// Every binding of the variable in the scope.
    pub(crate) bindings: Vec<Binding<'ast>>,
}

/// How a scope binds a variable that it shares with a generator.
pub(crate) enum Binding<'ast> {
    /// The target of an assignment, an assignment expression or a `for`
    /// statement.
    Name(&'ast ExprName),
    /// An augmented assignment, whose result ty does not record.
    Augmented(&'ast StmtAugAssign),
    Parameter(AnyParameterRef<'ast>),
    /// The name that an `except` clause gives to an exception.
    Handler(&'ast ExceptHandlerExceptHandler),
    /// A `def` statement, which binds a variable when decorated.
    Function(&'ast StmtFunctionDef),
    /// A name that a `match` pattern captures, which ty gives no type.
    Capture,
    /// Another binding, such as an import.
    Other,
}

/// The variables a stored generator expression shares with its scope.
pub(crate) fn shared<'a, 'ast>(
    model: &SemanticModel,
    parsed: &'ast ParsedModuleRef,
    generator: &'a ExprGenerator,
) -> Vec<Shared<'a, 'ast>> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let Some(scope) = index.try_node_scope(NodeWithScopeRef::GeneratorExpression(generator)) else {
        return Vec::new();
    };
    let Some((_, outer)) = index
        .ancestor_scopes(scope)
        .skip(1)
        .find(|(_, outer)| outer.kind() != ScopeKind::Comprehension)
    else {
        return Vec::new();
    };
    let (binder, parameters, body) = match outer.kind() {
        ScopeKind::Module => (None, None, &parsed.suite()[..]),
        ScopeKind::Function => {
            let Some(def) = outer.node().as_function() else {
                return Vec::new();
            };
            let def = def.node(parsed);
            (Some(def.range()), Some(&*def.parameters), &def.body[..])
        }
        _ => return Vec::new(),
    };
    let loads = lazy_loads(generator);
    let mut targets = Targets::default();
    targets.visit_body(body);
    generator_free_names(model, parsed, generator, binder.is_none())
        .into_iter()
        .filter(|free| {
            free.binder == binder
                && (free.rebound
                    || deletes(body, &free.name.id)
                    || !matches!(free.bindings.as_slice(),
                        [binding] if runs_before(parameters, body, generator.start(), *binding)))
        })
        .map(|free| {
            let mut reads: Vec<&ExprName> = loads
                .iter()
                .copied()
                .filter(|load| load.ctx.is_load() && load.id == free.name.id)
                .collect();
            reads.sort_by_key(Ranged::start);
            let bindings = bindings(parameters, &targets, &free.bindings);
            Shared { reads, bindings }
        })
        .collect()
}

/// The binding at each of `ranges` in `suite`, of a variable that `function`
/// holds, or the module without one.
pub(crate) fn bindings_at<'ast>(
    function: Option<&'ast StmtFunctionDef>,
    suite: &'ast [Stmt],
    ranges: &[TextRange],
) -> Vec<Binding<'ast>> {
    let mut targets = Targets::default();
    targets.visit_body(suite);
    bindings(function.map(|def| &*def.parameters), &targets, ranges)
}

/// The variables that `def` reads from the module or from a function in
/// `enclosing`, and that this scope can bind more than once.
pub(crate) fn rebound<'a, 'ast>(
    model: &SemanticModel,
    parsed: &'ast ParsedModuleRef,
    enclosing: &[&'ast StmtFunctionDef],
    def: &'a StmtFunctionDef,
) -> Vec<Shared<'a, 'ast>> {
    let mut loads = Loads(Vec::new());
    loads.visit_body(&def.body);
    reads(model, parsed, def.range(), loads.0.clone(), true)
        .into_iter()
        .filter_map(|free| {
            let outer = enclosing
                .iter()
                .find(|outer| Some(outer.range()) == free.binder);
            let parameters = outer.map(|outer| &*outer.parameters);
            let body = outer.map_or(parsed.suite().as_slice(), |outer| &outer.body);
            let once = !free.rebound
                && !deletes(body, &free.name.id)
                && matches!(free.bindings.as_slice(),
                    [binding] if runs_before(parameters, body, body.last()?.end(), *binding));
            if once {
                return None;
            }
            let mut targets = Targets::default();
            targets.visit_body(body);
            let reads = loads
                .0
                .iter()
                .copied()
                .filter(|load| load.ctx.is_load() && load.id == free.name.id)
                .collect();
            let bindings = bindings(parameters, &targets, &free.bindings);
            Some(Shared { reads, bindings })
        })
        .collect()
}

// The binding at each of `ranges`: a parameter in `parameters`, or a name
// among `targets`.
fn bindings<'ast>(
    parameters: Option<&'ast Parameters>,
    targets: &Targets<'ast>,
    ranges: &[TextRange],
) -> Vec<Binding<'ast>> {
    ranges
        .iter()
        .map(|&range| {
            let parameter = parameters.and_then(|parameters| {
                parameters
                    .iter()
                    .find(|parameter| parameter.name().range() == range)
            });
            if let Some(parameter) = parameter {
                return Binding::Parameter(parameter);
            }
            let augmented = targets
                .augmented
                .iter()
                .find(|assign| assign.target.range() == range);
            if let Some(assign) = augmented {
                return Binding::Augmented(assign);
            }
            let handler = targets.handlers.iter().find(|clause| {
                let name = clause.name.as_ref();
                name.is_some_and(|name| name.range() == range)
            });
            if let Some(handler) = handler {
                return Binding::Handler(handler);
            }
            if let Some(&def) = targets
                .functions
                .iter()
                .find(|def| def.name.range() == range)
            {
                return Binding::Function(def);
            }
            let other = if targets.captures.contains(&range) {
                Binding::Capture
            } else {
                Binding::Other
            };
            targets
                .names
                .iter()
                .find(|target| target.range() == range)
                .map_or(other, |target| Binding::Name(target))
        })
        .collect()
}

/// Report whether the function `outer` binds `free` once, before `def`, on
/// every path, so `def`, which `outer` contains, can read the value the
/// binding gives.
pub(crate) fn fixed(outer: &StmtFunctionDef, def: &StmtFunctionDef, free: &Free) -> bool {
    !free.rebound
        && !deletes(&outer.body, &free.name.id)
        && matches!(free.bindings.as_slice(),
            [binding] if runs_before(Some(&outer.parameters), &outer.body, def.start(), *binding))
}

/// Report whether a function that `outer` defines reads `name` from `outer`
/// without [`fixed`] proving its value, so `outer` keeps it in a cell that
/// every function reading it shares.
pub(crate) fn shared_with_functions(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    outer: &StmtFunctionDef,
    name: &str,
) -> bool {
    super::scope_functions(model, &outer.body)
        .into_iter()
        .any(|def| {
            free_names(model, parsed, def).iter().any(|free| {
                free.name.id == name
                    && free.binder == Some(outer.range())
                    && !fixed(outer, def, free)
            })
        })
}

/// Every binding of `free` in the function `outer`.
pub(crate) fn outer_bindings<'ast>(
    outer: &'ast StmtFunctionDef,
    free: &Free,
) -> Vec<Binding<'ast>> {
    let mut targets = Targets::default();
    targets.visit_body(&outer.body);
    bindings(Some(&outer.parameters), &targets, &free.bindings)
}

// Report whether `binding`, the only binding of a name, binds it on every
// path before `start`: as a parameter, or in a statement directly in
// `body` that ends before `start`. An assignment expression may not run.
fn runs_before(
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
                    | Stmt::ClassDef(_)
                    | Stmt::Import(_)
                    | Stmt::ImportFrom(_)
            ) && stmt.range().contains_range(binding)
                && !named::header_targets(stmt)
                    .iter()
                    .any(|target| target.range() == binding)
        })
}

/// Report whether a `del` statement in `body` deletes `name`, outside
/// nested scopes.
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

// The names in `loads` that a scope outside `inner` binds.
fn reads<'a>(
    model: &SemanticModel,
    parsed: &ParsedModuleRef,
    inner: TextRange,
    loads: Vec<&'a ExprName>,
    module: bool,
) -> Vec<Free<'a>> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let rebound = Rebound::new(model, parsed);
    let mut free: Vec<Free> = Vec::new();
    for name in loads {
        if free.iter().any(|found| found.name.id == name.id)
            || super::unreachable(model, name.range())
        {
            continue;
        }
        // A function's own bindings of a `nonlocal` name can reach a read.
        if let Some(((scope, _), bindings)) = rebound.find(model, name)
            && !scope.is_global()
        {
            if let Some(function) = index.scope(scope).node().as_function() {
                let binder = function.node(parsed).range();
                if !inner.contains_range(binder) {
                    free.push(Free {
                        name,
                        binder: Some(binder),
                        bindings: bindings.to_vec(),
                        rebound: true,
                    });
                }
            }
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
        let self_decorated = matches!(
            definition.kind(db),
            DefinitionKind::Function(function)
                if function.node(parsed).range() == inner
                    && !super::decorators::applied(model, function.node(parsed)).is_empty()
        );
        if (scope.is_global() && !module) || (inner.contains_range(target) && !self_decorated) {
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
        } else if let NodeWithScopeKind::Lambda(outer) = index.scope(scope).node() {
            Some(outer.node(parsed).range())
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
            rebound: false,
        });
    }
    free
}

// Every use of a name. A binding counts only for a `nonlocal` name, since no
// definition reaches it.
struct Loads<'a>(Vec<&'a ExprName>);

// The names that assignments, assignment expressions, `for` statements and
// augmented assignments bind, and where `match` patterns capture a name.
#[derive(Default)]
struct Targets<'a> {
    names: Vec<&'a ExprName>,
    augmented: Vec<&'a StmtAugAssign>,
    handlers: Vec<&'a ExceptHandlerExceptHandler>,
    functions: Vec<&'a StmtFunctionDef>,
    captures: Vec<TextRange>,
}

impl<'a> Visitor<'a> for Targets<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::AugAssign(assign) => self.augmented.push(assign),
            Stmt::FunctionDef(def) => self.functions.push(def),
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && name.ctx.is_store()
        {
            self.names.push(name);
        }
        visitor::walk_expr(self, expr);
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        self.handlers.push(clause);
        visitor::walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        self.captures
            .extend(pattern.capture_name().map(Ranged::range));
        visitor::walk_pattern(self, pattern);
    }
}

impl<'a> Visitor<'a> for Loads<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr {
            self.0.push(name);
        }
        visitor::walk_expr(self, expr);
    }
}

/// The value of each binding of a name in the scope that binds it at
/// `target`, or `None` for a binding other than an assignment to the
/// name alone. Parameters are left out, since ty holds every binding to
/// their declared types.
pub(crate) fn binding_values<'ast>(
    model: &SemanticModel,
    parsed: &'ast ParsedModuleRef,
    target: TextRange,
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
            .find(|definition| definition.kind(db).target_range(parsed) == target)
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
