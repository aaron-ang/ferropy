//! Check syntax and types before emitting any statements.

mod aliases;
mod classes;
mod exits;
mod items;
mod module_getattr;
mod named;
mod operators;
mod patterns;
mod stale;
mod type_checking;
mod unpacking;

use std::{collections::HashSet, mem, ptr, slice};

use ruff_db::{parsed::ParsedModuleRef, source};
use ruff_python_ast::{
    Alias, CmpOp, Comprehension, Decorator, ExceptHandler, Expr, ExprAttribute, ExprCall,
    ExprContext, ExprGenerator, ExprLambda, ExprList, ExprName, ExprStarred, ExprTuple,
    InterpolatedStringElement, Keyword, MatchCase, Operator, Parameter, Parameters, Pattern, Stmt,
    StmtAugAssign, StmtFor, StmtFunctionDef, StmtImportFrom, StmtRaise, StmtReturn, StmtTry,
    StmtWhile, StmtWith, UnaryOp,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextLen, TextRange};
use ty_python_core::{FileScopeId, semantic_index};
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, ProgramEnvironment, Type},
};

use crate::{
    analysis::{
        self, CallableAnnotation,
        aliases::{InferredType, TypeName},
        classes::{Classes, Lookup, Role},
        closure::{self, Binding},
        decorators,
        dunder::Dunder,
        exceptions,
        literals::Uses,
        managers, narrowing,
        rebinding::{self, Rebound},
        unwinding,
    },
    codegen::{self, Crate, bytes},
    diagnostics::Report,
    exports,
    program::{self, FunctionRead, Module, Program, Source},
    rust_type::{self, ClassScope, RustType, UnsupportedType},
    syntax::{self, Unsupported},
};

/// Check every module of a program and its import cycles, and collect the
/// findings in one report.
pub(crate) fn validate(program: &Program, classes: &Classes, kind: Crate) -> Result<(), Report> {
    let mut tainted = vec![HashSet::new(); program.modules.len()];
    let rebound: Vec<_> = program
        .modules
        .iter()
        .map(|module| Rebound::new(&module.model, &module.parsed))
        .collect();
    let mut report = loop {
        let mut changed = false;
        let mut report = Report::default();
        for module in (0..program.modules.len()).rev() {
            let (findings, bindings) =
                validate_module(program, classes, module, &tainted, &rebound);
            let before = tainted[module].len();
            tainted[module].extend(bindings);
            changed |= tainted[module].len() != before;
            report.extend(findings);
        }
        if !changed {
            break report;
        }
    };
    stale::check(program, classes, &mut report);
    program.check_cycles(&mut report);
    if kind == Crate::Library {
        check_library(program, &mut report);
    }
    report.check()
}

// Rust cannot spell some Python names, and `__import__` is the initializer.
// A failed import leaves the partial module alive for its cycle, while a
// library resets its state.
fn check_library(program: &Program, report: &mut Report) {
    let entry = &program.modules[0];
    for stmt in entry.parsed.suite() {
        if let Stmt::FunctionDef(def) = stmt
            && exports::selected(program, def)
            && decorators::decorated(program, 0, def)
            && !analysis::unreachable(&entry.model, stmt.range())
        {
            let construct = "decorator on a function that a library build exports";
            report.add(
                entry.model.file(),
                def.name.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
    }
    for stmt in entry.parsed.suite() {
        if let Stmt::FunctionDef(def) = stmt
            && exports::selected(program, def)
            && matches!(
                def.name.as_str(),
                "_" | "self" | "super" | "crate" | "Self" | "__import__"
            )
            && !analysis::unreachable(&entry.model, stmt.range())
        {
            let construct = format!("a library function named `{}`", def.name);
            report.add(
                entry.model.file(),
                def.name.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
    }
    check_exported_types(program, report);
    let suite = entry.parsed.suite();
    for def in analysis::scope_functions(&entry.model, suite) {
        let top_level = suite
            .iter()
            .any(|stmt| matches!(stmt, Stmt::FunctionDef(top) if ptr::eq(top, def)));
        // The module check reports a marked def in a block.
        if !top_level && exports::selected(program, def) && !exports::marked(program, 0, def) {
            let construct = format!("a library function `{}` defined in a block", def.name);
            report.add(
                entry.model.file(),
                def.name.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
    }
    for (index, module) in program.modules.iter().enumerate() {
        if !module.cyclic {
            continue;
        }
        let closing = program::import_statements(module.parsed.suite(), program::Reach::All)
            .into_iter()
            .filter(|stmt| !analysis::unreachable(&module.model, stmt.range()))
            .find(|stmt| {
                let targets = match stmt {
                    Stmt::Import(import) => import
                        .names
                        .iter()
                        .flat_map(|alias| program.import_alias(index, alias))
                        .collect(),
                    Stmt::ImportFrom(import) => program.import_from(index, import),
                    _ => Vec::new(),
                };
                targets.iter().any(|&target| program.modules[target].cyclic)
            });
        if let Some(stmt) = closing {
            report.add(
                module.model.file(),
                stmt.range(),
                "import-cycle",
                Unsupported::new("an import cycle in a library", false).message(),
            );
        }
    }
}

// The crate does not export the program's classes, so an exported function
// cannot take or return their objects.
fn check_exported_types(program: &Program, report: &mut Report) {
    let entry = &program.modules[0];
    let model = &entry.model;
    let environment = model.program_environment();
    for def in entry
        .parsed
        .suite()
        .iter()
        .filter_map(Stmt::as_function_def_stmt)
    {
        if !exports::selected(program, def) || analysis::unreachable(model, def.range()) {
            continue;
        }
        let parameters = def.parameters.iter_non_variadic_params();
        let annotations = parameters
            .filter_map(|param| param.parameter.annotation.as_deref())
            .chain(def.returns.as_deref());
        for annotation in annotations {
            let parts = match analysis::callable_annotation(model, annotation) {
                Some(callable) => {
                    let params = callable.params.unwrap_or_default().iter();
                    params.chain([callable.returns]).collect()
                }
                None => vec![annotation],
            };
            for part in parts {
                let classes = program.classes.scope(None);
                if part.inferred_type(model).is_some_and(|ty| {
                    rust_type::holds_object(model.db(), &environment, classes, ty)
                }) {
                    let construct = "an object in the signature of a library function";
                    report.add(
                        model.file(),
                        part.range(),
                        "unsupported-type",
                        Unsupported::new(construct, true).message(),
                    );
                }
            }
        }
    }
}

fn validate_module(
    program: &Program,
    classes: &Classes,
    module: usize,
    poisoned: &[HashSet<TextRange>],
    rebound: &[Rebound],
) -> (Report, HashSet<TextRange>) {
    let Module { model, parsed, .. } = &program.modules[module];
    let report = Report::from_ty(model);
    // Inference on parser recovery nodes can produce misleading secondary errors.
    if !parsed.has_valid_syntax() {
        return (report, HashSet::new());
    }
    let source = source::source_text(model.db(), model.file());
    let ty_errors = report.ranges(model.file()).collect();
    let mut validator = Validator {
        program,
        module,
        model,
        parsed,
        source: source.as_str(),
        environment: model.program_environment(),
        report,
        typed: true,
        clauses: Vec::new(),
        class_body: false,
        classes,
        class: None,
        enclosing: Vec::new(),
        supers: HashSet::new(),
        deferred: HashSet::new(),
        in_method: false,
        parameters: ParameterKind::Plain,
        functions: HashSet::new(),
        imported: imported(model, parsed.suite()),
        tainted: HashSet::new(),
        poisoned,
        rebound,
        ty_errors,
        holders: HashSet::new(),
    };
    validator.visit_body(parsed.suite());
    validator.unproven(None, parsed.suite());
    validator.check_rebound();
    named::check(model, parsed.suite(), &mut validator.report);
    type_checking::check(model, parsed, &mut validator.report);
    aliases::check(
        program,
        classes,
        module,
        parsed.suite(),
        &mut validator.report,
    );
    module_getattr::check(model, parsed, &mut validator.report);
    (validator.report, validator.tainted)
}

struct Validator<'a, 'db> {
    program: &'a Program<'db>,
    module: usize,
    model: &'a SemanticModel<'db>,
    parsed: &'a ParsedModuleRef,
    source: &'a str,
    environment: ProgramEnvironment<'db>,
    report: Report,
    // Whether to check types. Code inside a lambda or a `raise` that
    // the gate rejects only gets syntax checks, because its names have no
    // usable types.
    typed: bool,
    // The `except` and `finally` clauses around the code, innermost last.
    clauses: Vec<Clause>,
    // Whether the code is in a class body, outside any function, where
    // every `def` defines a method.
    class_body: bool,
    classes: &'a Classes<'a, 'db>,
    // The class whose body holds the code.
    class: Option<usize>,
    // The functions whose bodies the visitor is in, outermost first, each
    // with the names of the functions defined in its scope.
    enclosing: Vec<(&'a StmtFunctionDef, HashSet<&'a str>)>,
    // The calls of `super` that stand directly in the body of a method.
    supers: HashSet<TextRange>,
    // The calls of an overridden method that can defer whose result a method
    // returns.
    deferred: HashSet<TextRange>,
    // Whether the outermost enclosing function is a method, whose nested
    // functions the emitter does not lift.
    in_method: bool,
    // Whether the parameters being checked are those of an `__exit__` method,
    // which can have the types of `managers::opaque_annotation`.
    parameters: ParameterKind,
    functions: HashSet<&'a str>,
    // Names the module's imports bind, which its functions must not reuse.
    imported: HashSet<&'a str>,
    // Binding names whose type error was already reported, through their
    // annotation, their assigned value or an unsupported statement. Reading
    // such a name repeats the error.
    tainted: HashSet<TextRange>,
    poisoned: &'a [HashSet<TextRange>],
    // The variables that functions rebind in each module.
    rebound: &'a [Rebound],
    // Ranges ty reports, whose types are a consequence of that error.
    ty_errors: HashSet<TextRange>,
    // Expressions whose value can be a generator: what a statement
    // iterates, assigns to a name or returns, and arguments that a consumer
    // iterates or the program's own function receives.
    holders: HashSet<TextRange>,
}

impl<'a, 'db> Validator<'a, 'db> {
    fn class_scope(&self) -> ClassScope<'a> {
        self.program.classes.scope(self.class)
    }

    fn rust_type(&self, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        let db = self.model.db();
        rust_type::to_rust_type(db, &self.environment, self.class_scope(), ty)
    }

    // The type that an annotation of a method has for an object of `class`,
    // which `Self` stands for.
    fn type_for(&self, class: usize, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        let scope = self.program.classes.scope(Some(class));
        rust_type::to_rust_type(self.model.db(), &self.environment, scope, ty)
    }

    // Check the classes that an `except` clause matches, or that `method` of
    // an exception group matches, which takes a function too.
    fn visit_caught_classes(&mut self, classes: &Expr, method: Option<&str>) {
        for class in exceptions::named(classes) {
            let builtin = exceptions::builtin_line(self.model, class);
            let unsupported = match builtin.as_deref() {
                Some([name, ..]) => {
                    let Some(planned) = exceptions::missing(name) else {
                        continue;
                    };
                    let construct = format!("matching an exception with `{name}`");
                    Unsupported::new(construct, planned)
                }
                _ if self.named_class(class).is_some() || self.reads_alias(class) => continue,
                _ => {
                    let function = class.is_lambda_expr()
                        || matches!(
                            class.inferred_type(self.model),
                            Some(Type::FunctionLiteral(_) | Type::Callable(_))
                        );
                    let construct = match method {
                        Some(method) if function => format!("`{method}` with a function"),
                        _ => "matching an exception with a value other than the name of a class"
                            .to_owned(),
                    };
                    Unsupported::new(construct, true)
                }
            };
            self.unsupported(class.range(), &unsupported);
        }
    }

    // Report the group classes in `classes`, which `matcher` cannot match.
    fn check_no_groups(&mut self, classes: &Expr, matcher: &str) {
        for class in exceptions::named(classes) {
            if let Some([name, ..]) = exceptions::builtin_line(self.model, class).as_deref()
                && exceptions::is_group(name)
            {
                let construct = format!("{matcher} `{name}`");
                self.unsupported(class.range(), &Unsupported::new(construct, false));
            }
        }
    }

    // The emitter resolves the classes an `isinstance` call names.
    fn visit_isinstance(&mut self, value: &'a Expr, classes: &'a Expr) {
        for arg in [value, classes] {
            if arg.is_starred_expr() {
                self.unsupported(arg.range(), &syntax::starred_argument());
            }
        }
        self.visit_expr(value);
        let names: Vec<_> = match classes {
            Expr::Tuple(tuple) => tuple.elts.iter().collect(),
            Expr::Starred(_) => Vec::new(),
            _ => vec![classes],
        };
        if let Some(unsupported) = narrowing::unproven(self.model, value, &names) {
            self.unsupported(value.range(), &unsupported);
        }
        for name in names {
            if let Some([class, ..]) = exceptions::builtin_line(self.model, name).as_deref() {
                if let Some(planned) = exceptions::missing(class) {
                    let construct = format!("`isinstance` with `{class}`");
                    self.unsupported(name.range(), &Unsupported::new(construct, planned));
                }
            } else if self.typed
                && analysis::builtin_class(self.model, name).is_none()
                && self.named_class(name).is_none()
                && !self.reads_alias(name)
            {
                self.add(
                    name,
                    "unsupported-class",
                    "is not a class that isinstance supports",
                );
            }
        }
    }

    fn visit_with(&mut self, statement: &'a StmtWith) {
        for item in &statement.items {
            self.untyped(|validator| validator.visit_with_item(item));
            // The emitter calls `__enter__` and `__exit__` of an object of
            // the program's classes, and of no other value.
            if !matches!(
                self.operand_type(&item.context_expr),
                Some(RustType::Object(_))
            ) {
                let construct = "a `with` statement over a value that is not an object of the program's classes";
                self.unsupported(
                    item.context_expr.range(),
                    &Unsupported::new(construct, false),
                );
            }
            if let Some(target) = &item.optional_vars {
                self.visit_stored(target, None);
            }
        }
        self.visit_body(&statement.body);
    }

    // Check a `try` statement. CPython's `finally` clause raises the pending
    // exception again for a `raise` without one, which the emitter does not.
    fn visit_try(&mut self, clauses: &'a StmtTry) {
        self.visit_body(&clauses.body);
        let last = clauses.handlers.len().saturating_sub(1);
        for (index, handler) in clauses.handlers.iter().enumerate() {
            // Python raises `TypeError` where an `except*` clause names one.
            let ExceptHandler::ExceptHandler(clause) = handler;
            if let Some(classes) = clause.type_.as_deref().filter(|_| clauses.is_star) {
                self.check_no_groups(classes, "`except*` clause that catches");
            }
            // CPython raises `SyntaxError` for a bare `except:` that another clause follows.
            if clause.type_.is_none() && index < last {
                self.unsupported(
                    clause.range,
                    &Unsupported::new("a bare `except:` clause before another clause", false),
                );
            }
            // CPython raises `SyntaxError` for a jump that leaves an `except*` clause.
            if clauses.is_star {
                for (range, keyword) in leaving_jumps(&clause.body) {
                    self.unsupported(
                        range,
                        &Unsupported::new(format!("`{keyword}` in an `except*` clause"), false),
                    );
                }
            }
            self.visit_except_handler(handler);
        }
        self.visit_body(&clauses.orelse);
        self.clauses.push(Clause::Finally);
        self.visit_body(&clauses.finalbody);
        self.clauses.pop();
    }

    fn unproven(&mut self, parameters: Option<&Parameters>, body: &[Stmt]) {
        for (range, unsupported) in unwinding::unproven(
            self.model,
            self.class_scope(),
            &self.rebound[self.module],
            parameters,
            body,
        ) {
            self.unsupported(range, &unsupported);
        }
    }

    fn visit_raise(&mut self, raise: &'a StmtRaise) {
        if raise.exc.is_none() && !matches!(self.clauses.last(), Some(Clause::Except)) {
            let construct = "`raise` without an exception outside an `except` clause";
            self.unsupported(raise.range(), &Unsupported::new(construct, true));
        }
        for exception in [&raise.exc, &raise.cause].into_iter().flatten() {
            self.visit_raised(exception);
        }
    }

    // Visit an expression that names or makes the exception that a `raise`
    // statement raises or gives as the cause.
    fn visit_raised(&mut self, exception: &'a Expr) {
        if let Some([class, ..]) = exceptions::builtin_line(self.model, exception).as_deref() {
            if let Some(planned) = exceptions::uncreatable(class) {
                let construct = format!("raising `{class}`");
                self.unsupported(exception.range(), &Unsupported::new(construct, planned));
            }
        } else if let Some(class) = self.named_class(exception) {
            if let Lookup::Function { def, .. } = self.classes.lookup(class, "__init__")
                && def
                    .parameters
                    .iter_non_variadic_params()
                    .skip(1)
                    .any(|parameter| parameter.default.is_none())
            {
                let name = &self.classes.entries[class].statement.name;
                let construct = format!("raising `{name}` without the arguments that it needs");
                self.unsupported(exception.range(), &Unsupported::new(construct, false));
            }
        } else {
            self.visit_expr(exception);
        }
    }

    fn visit_import_from(&mut self, import: &'a StmtImportFrom) {
        let range = import.module.as_ref().map_or(import.range(), Ranged::range);
        if !Self::traceback_import(import)
            && self.import(import.module.as_deref(), import.level, range)
        {
            for alias in &import.names {
                let name = alias.asname.as_ref().unwrap_or(&alias.name);
                self.tainted.insert(name.range());
            }
        } else {
            match self
                .program
                .source(self.module, import.module.as_deref(), import.level)
            {
                Source::FirstParty => self.first_party_import(import),
                Source::Inert => {
                    for alias in &import.names {
                        self.check_inert(import, alias);
                    }
                }
                _ => {}
            }
        }
    }

    // Report whether `iter` is an object whose class, or a subclass, lacks an
    // `__iter__`, which the emitter cannot iterate.
    fn uniterable_object(&self, iter: &Expr) -> bool {
        let Some(RustType::Object(class)) = self.operand_type(iter) else {
            return false;
        };
        self.program
            .classes
            .family(class.index)
            .any(|concrete| self.classes.defined(concrete, Dunder::Iter).is_none())
    }

    fn visit_iteration(&mut self, iter: &'a Expr, target: &'a Expr) {
        // ty takes an object with `__getitem__` for an iterable, but the emitter
        // iterates an object only through its `__iter__`.
        if self.uniterable_object(iter) {
            self.unsupported(
                iter.range(),
                &Unsupported::new("iterating over an object", false),
            );
        }
        self.check_iterated_unpacking(target, iter);
        let mut value = iter;
        if let Expr::Generator(generator) = iter {
            self.visit_consumed(iter, generator);
            value = &generator.elt;
        } else if let Expr::Call(call) = iter
            && analysis::builtin(self.model, &call.func, "range")
        {
            self.check_syntax(iter);
            self.visit_call_arguments(call, false);
            if !target.is_name_expr() {
                self.unsupported(
                    target.range(),
                    &Unsupported::new(
                        "`for` loop over `range` with a target other than a name",
                        false,
                    ),
                );
                self.taint(target);
                self.visit_expr(target);
                return;
            }
            // Nothing checks the type of the `range`, which has no
            // representation, so the target reports its own type.
            self.visit_target(target, None);
            return;
        } else if let Some(dict) = self.dict_view(iter) {
            // Nothing checks the view, so the target is checked against the
            // dict and reports its own type.
            self.visit_expr(dict);
            value = dict;
        } else {
            self.holders.insert(iter.range());
            self.check_union(iter);
            self.visit_expr(iter);
        }
        self.visit_iterated_target(target, value);
    }

    // A deleted name has no type to check, but the container and key of a
    // deleted item do. Calls bind the module's functions and imports
    // directly, and a type variable or alias has no value, so deleting their names
    // cannot unbind them.
    fn visit_deletion(&mut self, target: &'a Expr) {
        match target {
            Expr::Name(name)
                if self.enclosing.is_empty()
                    && (self.functions.contains(name.id.as_str())
                        || self.imported.contains(name.id.as_str())
                        || self.type_name(&name.id)) =>
            {
                let construct = format!(
                    "deleting the function, import, type variable or type alias `{}`",
                    name.id
                );
                self.unsupported(name.range(), &Unsupported::new(construct, false));
            }
            Expr::Name(name) if rebinding::is_nonlocal(self.model, name) => {
                let construct = format!("deleting `{}`, which an outer function binds,", name.id);
                self.unsupported(name.range(), &Unsupported::new(construct, false));
            }
            Expr::Name(_) => {}
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for element in elts {
                    self.visit_deletion(element);
                }
            }
            Expr::Attribute(attr) if self.object_attribute(attr, false) => {}
            Expr::Subscript(sub) => {
                self.check_union(&sub.value);
                self.visit_expr(&sub.value);
                match sub.slice.as_ref() {
                    Expr::Slice(slice) => {
                        for bound in [&slice.lower, &slice.upper, &slice.step]
                            .into_iter()
                            .flatten()
                        {
                            self.visit_expr(bound);
                        }
                    }
                    key => self.visit_expr(key),
                }
                self.check_item(target, sub, items::Access::Delete, None);
            }
            _ => self.visit_expr(target),
        }
    }

    fn type_name(&self, name: &str) -> bool {
        let suite = self.parsed.suite().iter();
        suite
            .filter_map(|stmt| analysis::aliases::type_name(self.model, stmt))
            .any(|declared| declared.name.id == name)
    }

    // Visit the iterable that `min`, `max` or `sorted` orders. The emitter
    // runs a `range`, a dict view or a generator expression there without a
    // value of its type.
    fn visit_ordered_iterable(&mut self, iterable: &'a Expr) {
        if let Expr::Call(call) = iterable
            && analysis::builtin(self.model, &call.func, "range")
        {
            self.check_syntax(iterable);
            self.visit_arguments(&call.arguments);
        } else if let Expr::Generator(generator) = iterable {
            self.visit_consumed(iterable, generator);
        } else if let Some(dict) = self.dict_view(iterable) {
            self.visit_expr(dict);
        } else {
            self.holders.insert(iterable.range());
            self.visit_expr(iterable);
        }
    }

    fn dict_view<'e>(&self, expr: &'e Expr) -> Option<&'e Expr> {
        let Expr::Call(call) = expr else {
            return None;
        };
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return None;
        };
        let ty = attr.value.inferred_type(self.model)?;
        let is_dict = self.rust_type(ty) == Ok(RustType::Dict);
        (is_dict
            && call.arguments.is_empty()
            && matches!(attr.attr.as_str(), "keys" | "values" | "items"))
        .then_some(attr.value.as_ref())
    }

    // Visit an assignment target. Names assigned a value with a type error
    // repeat that error, so they are tainted instead of reported.
    fn visit_target(&mut self, target: &'a Expr, value: Option<&Expr>) {
        self.taint_target(target, value);
        let stored = value.and_then(|value| self.operand_type(value));
        self.visit_stored(target, stored);
    }

    // Check the target of a `for` loop, which stores an element of `value`.
    // The element's type is not known here, so an item target gets no value
    // check.
    fn visit_iterated_target(&mut self, target: &'a Expr, value: &Expr) {
        self.taint_target(target, Some(value));
        self.visit_stored(target, None);
    }

    fn visit_stored(&mut self, target: &'a Expr, stored: Option<RustType>) {
        self.check_stored_items(target, stored);
        self.visit_expr(target);
    }

    // Check each item that an assignment to `target` stores. The types of the
    // elements that a tuple or list target unpacks are not known here.
    fn check_stored_items(&mut self, target: &Expr, stored: Option<RustType>) {
        match target {
            Expr::Subscript(sub) => {
                self.check_item(target, sub, items::Access::Set, stored);
            }
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for elt in elts {
                    self.check_stored_items(elt, None);
                }
            }
            Expr::Starred(starred) => {
                self.check_stored_items(&starred.value, Some(RustType::List));
            }
            _ => {}
        }
    }

    fn taint_target(&mut self, target: &Expr, value: Option<&Expr>) {
        if value.is_some_and(|value| {
            self.type_error(value).is_some() || self.ty_errors.contains(&value.range())
        }) {
            self.taint(target);
        }
    }

    fn taint(&mut self, target: &Expr) {
        match target {
            Expr::Name(name) => {
                self.tainted.insert(name.range);
            }
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for elt in elts {
                    self.taint(elt);
                }
            }
            Expr::Starred(starred) => self.taint(&starred.value),
            _ => {}
        }
    }

    // Report whether every binding that can supply this name was tainted.
    fn tainted_global(&self, module: usize, name: &str) -> bool {
        self.program
            .module_definitions(module, name)
            .is_some_and(|reaching| {
                let definitions = reaching.definitions();
                !definitions.is_empty()
                    && definitions.iter().all(|definition| {
                        self.poisoned[module].contains(
                            &definition
                                .focus_range(self.model.db(), &self.program.modules[module].parsed)
                                .range(),
                        )
                    })
            })
    }

    fn tainted_read(&self, expr: &Expr) -> bool {
        if let Expr::Attribute(attr) = expr
            && let Some(module) = self.program.module_of(self.module, &attr.value)
        {
            return self.tainted_global(module, &attr.attr);
        }
        let Expr::Name(name) = expr else {
            return false;
        };
        if name.ctx.is_store() {
            return self.tainted.contains(&name.range);
        }
        let db: &dyn ty_python_core::Db = self.model.db();
        self.model
            .reaching_definitions(name)
            .is_some_and(|reaching| {
                let definitions = reaching.definitions();
                !definitions.is_empty()
                    && definitions.iter().all(|definition| {
                        self.tainted
                            .contains(&definition.focus_range(db, self.parsed).range())
                    })
            })
    }

    // Return the code and reason for a value whose type has no Rust mapping.
    fn type_error(&self, expr: &Expr) -> Option<(&'static str, String)> {
        self.type_error_of(expr.inferred_type(self.model))
    }

    fn type_error_of(&self, ty: Option<Type<'db>>) -> Option<(&'static str, String)> {
        let db = self.model.db();
        Some(match ty {
            None => ("missing-type", "has no inferred type".to_owned()),
            Some(ty) => match self.rust_type(ty) {
                Ok(_) => return None,
                Err(UnsupportedType::Dynamic) => (
                    "dynamic-type",
                    format!("has type {}", ty.display(db, &self.environment)),
                ),
                Err(UnsupportedType::NotMapped(name)) => {
                    ("unsupported-type", format!("has type {name}"))
                }
            },
        })
    }

    // Report whether a parameter annotation has no representation. Each
    // part of a `Callable` annotation needs one.
    fn annotation_error(&self, annotation: &Expr) -> bool {
        // A parameter with no type of its own is tainted: its reads are
        // checked by the `__exit__` rules, not by their types.
        if self.parameters == ParameterKind::Exit
            && managers::opaque_annotation(self.model, annotation)
        {
            return true;
        }
        match analysis::callable_annotation(self.model, annotation) {
            Some(CallableAnnotation {
                params: Some(params),
                returns,
            }) => params
                .iter()
                .chain([returns])
                .any(|part| self.type_error(part).is_some()),
            _ => self.type_error(annotation).is_some(),
        }
    }

    // Report whether `import` binds `TracebackType` from `types`, which the
    // `__exit__` parameters can annotate.
    fn traceback_import(import: &StmtImportFrom) -> bool {
        import.level == 0
            && import.module.as_deref() == Some("types")
            && import
                .names
                .iter()
                .all(|alias| alias.name.as_str() == "TracebackType")
    }

    // Report a type error once, where it starts: not at an expression whose
    // operand has the same error, and not at a read of a reported name. A
    // function that a call passes as a value has no reported type.
    fn check_type(&mut self, expr: &Expr) {
        self.check_type_from(expr, &operands(expr));
    }

    // Report whether `expr` reads a type alias, or an attribute of one. The
    // alias check reports that read alone.
    fn reads_alias(&self, expr: &Expr) -> bool {
        let read = |expr: &Expr| self.program.reads_alias(self.module, expr);
        match expr {
            Expr::Attribute(attr) => read(expr) || read(&attr.value),
            _ => read(expr),
        }
    }

    // Check the type of `expr`, which can inherit an error from `operands`.
    fn check_type_from(&mut self, expr: &Expr, operands: &[&Expr]) {
        if !self.typed || self.reads_alias(expr) {
            return;
        }
        let Some((code, reason)) = self.type_error(expr) else {
            return;
        };
        let inherited = || {
            self.ty_errors.contains(&expr.range())
                || self.tainted_read(expr)
                || operands.iter().any(|operand| {
                    !self.function_value(operand)
                        && !self.iterable_source(operand)
                        && self.named_class(operand).is_none()
                        && self
                            .type_error(operand)
                            .is_some_and(|(found, _)| found == code)
                })
        };
        if code != "missing-type" && inherited() {
            return;
        }
        self.add(expr, code, &reason);
    }

    // Report the construct an expression uses, if the emitter never
    // translates it.
    fn check_syntax(&mut self, expr: &Expr) -> bool {
        let Some(unsupported) = syntax::expression(expr).or_else(|| self.unsupported_matmul(expr))
        else {
            return false;
        };
        if self.compares_object(expr) {
            return false;
        }
        self.unsupported(expr.range(), &unsupported);
        true
    }

    // Visit a generator expression that its consumer iterates where it is
    // written, so the generator itself needs no type.
    fn visit_consumed(&mut self, expr: &'a Expr, generator: &'a ExprGenerator) {
        if !self.check_syntax(expr) {
            for comprehension in &generator.generators {
                self.visit_comprehension(comprehension);
            }
            self.visit_expr(&generator.elt);
        }
    }

    // A generator expression in a clause of a `for` statement's generator
    // yields while the body runs, from copies of the variables it reads.
    // Report one that reads a variable the loop rebinds.
    fn check_rebound_reads(&mut self, stmt: &'a StmtFor) {
        let Expr::Generator(generator) = stmt.iter.as_ref() else {
            return;
        };
        let mut rebound = names(&stmt.target, ExprContext::Store);
        rebound.extend(stmt.body.iter().flat_map(analysis::stored_names));
        for clause in &generator.generators {
            if !clause.iter.is_generator_expr() {
                continue;
            }
            let own = names(&clause.iter, ExprContext::Store);
            let reads = names(&clause.iter, ExprContext::Load);
            if reads
                .iter()
                .any(|name| !own.contains(name) && rebound.contains(name))
            {
                let unsupported = Unsupported::new(
                    "generator expression in a `for` statement's generator that reads a variable the loop assigns",
                    true,
                );
                self.unsupported(clause.iter.range(), &unsupported);
            }
        }
    }

    // Report whether a call iterates each positional argument where it is
    // written: `set`, `frozenset` or a set method that takes iterables.
    fn consumes_arguments(&self, call: &ExprCall) -> bool {
        if !call.arguments.keywords.is_empty() {
            return false;
        }
        if ["set", "frozenset", "bytes"]
            .iter()
            .any(|name| analysis::builtin(self.model, &call.func, name))
        {
            return true;
        }
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return false;
        };
        let receiver = self.receiver(attr);
        if attr.attr.as_str() == "join" {
            return receiver == Some(RustType::Bytes);
        }
        let consumer = matches!(
            attr.attr.as_str(),
            "union"
                | "intersection"
                | "difference"
                | "symmetric_difference"
                | "issubset"
                | "issuperset"
                | "isdisjoint"
                | "update"
                | "intersection_update"
                | "difference_update"
                | "symmetric_difference_update"
        );
        consumer && receiver.is_some_and(RustType::is_set)
    }

    // The Rust type of the value whose attribute `attr` reads.
    fn receiver(&self, attr: &ExprAttribute) -> Option<RustType> {
        let ty = attr.value.inferred_type(self.model)?;
        self.rust_type(ty).ok()
    }

    // Check an attribute of a first-party module, a value of that module, and
    // report whether `expr` is one.
    fn module_attribute(&mut self, expr: &'a Expr) -> bool {
        let Expr::Attribute(attr) = expr else {
            return false;
        };
        if self.program.module_of(self.module, &attr.value).is_none()
            && !exports::module(self.program, self.model, &attr.value)
        {
            return false;
        }
        if attr.ctx.is_load() {
            // The module reports a value's error where it binds the value,
            // but that of a function or a class only where code uses it. A
            // module that always raises leaves its names without a type.
            if let Some(Type::FunctionLiteral(_) | Type::ClassLiteral(_) | Type::Never) =
                expr.inferred_type(self.model)
            {
                self.check_type_from(expr, &[]);
            } else {
                self.check_type(expr);
                let module = self.program.module_of(self.module, &attr.value);
                self.check_outside(
                    expr.range(),
                    expr.inferred_type(self.model),
                    module,
                    &attr.attr,
                );
            }
        } else {
            let unsupported = Unsupported::new("assigning to another module's attribute", false);
            self.unsupported(expr.range(), &unsupported);
        }
        true
    }

    // Check an expression whose value is a generator or an `Iterable`,
    // which only a holder can take, and report whether it is a generator
    // expression, whose parts this visits.
    fn generator(&mut self, expr: &'a Expr) -> bool {
        let literal = expr.is_generator_expr();
        let read = match expr {
            Expr::Name(name) => name.ctx.is_load(),
            Expr::Attribute(attribute) => attribute.ctx.is_load(),
            Expr::Subscript(subscript) => subscript.ctx.is_load(),
            Expr::Starred(starred) => starred.ctx.is_load(),
            _ => true,
        };
        let handle = if literal {
            Some(RustType::Generator)
        } else {
            read.then(|| self.handle(expr)).flatten()
        };
        let Some(handle) = handle else {
            return false;
        };
        if !self.holders.contains(&expr.range()) {
            if handle == RustType::Iterable {
                self.unsupported(expr.range(), &syntax::misplaced_iterable());
            } else if !literal || !self.check_syntax(expr) {
                self.unsupported(expr.range(), &syntax::misplaced_generator());
            }
            if literal {
                visitor::walk_expr(self, expr);
            }
            return literal;
        }
        if let Expr::Generator(generator) = expr {
            if !self.check_syntax(expr) {
                self.check_shared(generator);
            }
            // The generator can run after the clause ends, which unbinds the
            // exception.
            let clauses = mem::take(&mut self.clauses);
            self.visit_consumed(expr, generator);
            self.clauses = clauses;
        }
        literal
    }

    // ty types the code of a generator expression with the values the
    // variables it reads hold when the scope creates it, though a variable
    // the scope shares with it may change before it runs.
    // Accept a shared variable only where each value the scope can bind
    // has ty's type, up to the literal value of a scalar, which only a
    // subscript or code that ty proves never runs could depend on.
    // TODO: Delete this check once ty types those reads with every value
    // (astral-sh/ty#4876).
    fn check_shared(&mut self, generator: &ExprGenerator) {
        let shared = closure::shared(self.model, self.parsed, generator);
        let pruned = !shared.is_empty() && analysis::prunes(self.model, generator.range());
        let uses = Uses::in_generator(self.model, generator);
        for variable in &shared {
            for read in &variable.reads {
                if read.inferred_type(self.model).is_none() {
                    continue;
                }
                let Some(exact) = self.fits(read, &variable.bindings) else {
                    self.reject_shared(read);
                    break;
                };
                if !exact && (pruned || uses.contains(read.range())) {
                    self.reject_shared(read);
                    break;
                }
            }
        }
    }

    // ty narrows the variables that a function reads from the scopes around it
    // as if no code could bind them before the function ends, but the code
    // that consumes a generator runs at each `yield`. Accept a variable that
    // this code can bind only where each read allows for every value.
    fn check_resumed(&mut self, def: &'a StmtFunctionDef) {
        let enclosing: Vec<&StmtFunctionDef> = self.enclosing.iter().map(|(def, _)| *def).collect();
        for variable in closure::rebound(self.model, self.parsed, &enclosing, def) {
            let narrowed = variable.reads.iter().find(|read| {
                read.inferred_type(self.model).is_some()
                    && self.fits(read, &variable.bindings) != Some(true)
            });
            if let Some(read) = narrowed {
                let construct = format!(
                    "function that yields and reads `{}`, which may hold another value when the function resumes",
                    read.id
                );
                self.unsupported(read.range(), &Unsupported::new(construct, true));
            }
        }
    }

    fn reject_shared(&mut self, read: &ExprName) {
        let construct = format!(
            "generator expression that reads `{}`, which may hold another type when the generator runs",
            read.id
        );
        self.unsupported(read.range(), &Unsupported::new(construct, true));
    }

    // ty keeps a variable's narrowed type across a call, which can run a
    // function that rebinds the variable. Accept a read only at a type that
    // fits every binding, up to a literal value that nothing depends on. The emitter resolves functions, classes and
    // imports by name, so nothing may rebind one.
    fn check_rebound(&mut self) {
        let rebound = &self.rebound[self.module];
        let suite = self.parsed.suite();
        for ((scope, name), bindings) in rebound.iter() {
            let holder = self.function_scope(*scope);
            let bindings = closure::bindings_at(holder, suite, bindings);
            if bindings
                .iter()
                .any(|binding| Self::function_binding(binding))
            {
                let construct =
                    format!("rebinding `{name}`, which a function, class or import binds,");
                for range in rebinding::declarations(suite, name) {
                    self.unsupported(range, &Unsupported::new(construct.clone(), false));
                }
            }
        }
        for read in rebinding::reads(self.model, suite, rebound) {
            let Some(((holder, _), bindings)) = rebound.find(self.model, read) else {
                continue;
            };
            if read.inferred_type(self.model).is_none() {
                continue;
            }
            let bindings = closure::bindings_at(self.function_scope(holder), suite, bindings);
            if bindings
                .iter()
                .any(|binding| Self::function_binding(binding))
            {
                continue;
            }
            if let Some(ty) = read.inferred_type(self.model)
                && self.check_self(read.range(), ty, &read.id)
            {
                continue;
            }
            let exact = self.fits(read, &bindings);
            if exact.is_none_or(|exact| !exact && self.literals_decide()) {
                let construct = format!(
                    "narrowing `{}`, which a function can rebind, instead of a local variable",
                    read.id
                );
                self.unsupported(read.range(), &Unsupported::new(construct, false));
            }
        }
    }

    // Check a read, at `range` and of type `ty`, of the variable `name` of
    // `module`, which a function there can rebind at any time.
    fn check_outside(
        &mut self,
        range: TextRange,
        ty: Option<Type<'db>>,
        module: Option<usize>,
        name: &str,
    ) {
        let (Some(ty), Some(module)) = (ty, module) else {
            return;
        };
        let Some(bindings) = self.rebound[module].global(name) else {
            return;
        };
        if self.check_self(range, ty, name) {
            return;
        }
        let Module { model, parsed, .. } = &self.program.modules[module];
        let bindings = closure::bindings_at(None, parsed.suite(), bindings);
        if self
            .accepts(ty, model, &bindings)
            .is_none_or(|exact| !exact && self.literals_decide())
        {
            let construct = format!(
                "narrowing `{name}`, which a function of `{}` can rebind, instead of a local variable",
                self.program.modules[module].name
            );
            self.unsupported(range, &Unsupported::new(construct, false));
        }
    }

    // Reject a read, at `range` and of type `ty`, of the variable `name` that
    // a function can rebind, when `ty` is the `Self` of another method, and
    // report whether it is. ty exposes the class it means only as text.
    fn check_self(&mut self, range: TextRange, ty: Type<'db>, name: &str) -> bool {
        let db = self.model.db();
        let names_self = |ty: &Type<'db>| {
            // The text of a literal value can hold anything.
            !matches!(ty, Type::LiteralValue(_))
                && ty
                    .display(db, &self.environment)
                    .to_string()
                    .contains("Self@")
        };
        let found = match ty {
            Type::Union(union) => union.elements(db).iter().any(names_self),
            _ => names_self(&ty),
        };
        if found {
            let construct = format!("reading `{name}` as the `Self` of the method that assigns it");
            self.unsupported(range, &Unsupported::new(construct, false));
        }
        found
    }

    // Report whether ty decides any code of the program from a literal value
    // that a variable or a call has. The value of a stale read can reach such
    // code through other names, arguments and results.
    fn literals_decide(&self) -> bool {
        self.program
            .modules
            .iter()
            .any(|module| Uses::in_body(&module.model, module.parsed.suite()).decide())
    }

    fn function_scope(&self, scope: FileScopeId) -> Option<&'a StmtFunctionDef> {
        let db: &dyn ty_python_core::Db = self.model.db();
        let index = semantic_index(db, self.model.program_file());
        let function = index.scope(scope).node().as_function()?;
        Some(function.node(self.parsed))
    }

    // Report whether a variable that `read` reads through a shared cell can
    // hold the value of each of `bindings` at the type ty gives the read:
    // `Some(true)` when ty's type accepts every binding, `Some(false)` when
    // each other binding only has the same scalar Rust type, so code that ty
    // decides from a literal value may be wrong, and `None` otherwise.
    fn fits(&self, read: &ExprName, bindings: &[Binding]) -> Option<bool> {
        self.accepts(read.inferred_type(self.model)?, self.model, bindings)
    }

    // Report the same for a read of type `ty` and bindings in the module of
    // `model`.
    fn accepts(
        &self,
        ty: Type<'db>,
        model: &SemanticModel<'db>,
        bindings: &[Binding],
    ) -> Option<bool> {
        let db = self.model.db();
        let kind = self.rust_type(ty).ok().filter(|&kind| scalar(kind));
        let mut exact = true;
        for binding in bindings {
            let bound = match binding {
                Binding::Name(target) => vec![target.inferred_type(model)?],
                Binding::Augmented(assign) => self.augmented(assign, model)?,
                Binding::Parameter(parameter) => {
                    vec![parameter.as_parameter().inferred_type(model)?]
                }
                Binding::Handler(handler) => vec![handler.inferred_type(model)?],
                Binding::Capture | Binding::Other => return None,
            };
            for bound in bound {
                if bound.is_assignable_to(db, &self.environment, ty) {
                    continue;
                }
                let other = self.rust_type(bound).ok()?;
                if !kind.is_some_and(|kind| kind.join(other) == kind) {
                    return None;
                }
                exact = false;
            }
        }
        Some(exact)
    }

    // The types that cover the result of an augmented assignment, or `None`
    // for a result that the types of the operands do not show.
    fn augmented(
        &self,
        assign: &StmtAugAssign,
        model: &SemanticModel<'db>,
    ) -> Option<Vec<Type<'db>>> {
        let db = self.model.db();
        let class = |class: KnownClass| class.to_instance(db, &self.environment);
        let represented = |ty| self.rust_type(ty).ok();
        let target = assign.target.inferred_type(model)?;
        let value = assign.value.inferred_type(model)?;
        let bitwise = matches!(
            assign.op,
            Operator::BitAnd | Operator::BitOr | Operator::BitXor
        );
        let exponent = codegen::signed_literal(&assign.value);
        let element = |ty: Type<'db>| {
            [KnownClass::Set, KnownClass::FrozenSet]
                .into_iter()
                .find_map(|class| rust_type::specialization(db, &self.environment, ty, class))
                .and_then(|specialization| specialization.types(db).first().copied())
        };
        Some(match (represented(target)?, represented(value)?) {
            _ if assign.op == Operator::MatMult => return None,
            _ if assign.op == Operator::Pow && exponent.is_none() => return None,
            (RustType::String, _) => vec![class(KnownClass::Str)],
            (RustType::Bytes, _) => vec![class(KnownClass::Bytes)],
            // These change the target and store it again.
            (RustType::List | RustType::Set, _) => vec![target],
            (RustType::FrozenSet, _)
                if matches!(assign.op, Operator::BitAnd | Operator::Sub)
                    || element(value)?.is_assignable_to(
                        db,
                        &self.environment,
                        element(target)?,
                    ) =>
            {
                vec![target]
            }
            (left, RustType::String) if left.is_numeric() => vec![class(KnownClass::Str)],
            (left, RustType::Bytes) if left.is_numeric() => vec![class(KnownClass::Bytes)],
            (left, RustType::List) if left.is_numeric() => vec![value],
            (RustType::Bool, RustType::Bool) if bitwise => vec![class(KnownClass::Bool)],
            (RustType::Bool | RustType::Int, RustType::Bool | RustType::Int) => {
                let divides = assign.op == Operator::Div
                    || assign.op == Operator::Pow && exponent.is_some_and(|exponent| exponent < 0);
                vec![class(if divides {
                    KnownClass::Float
                } else {
                    KnownClass::Int
                })]
            }
            (RustType::Complex, right) if right.is_numeric() => vec![class(KnownClass::Complex)],
            (left, RustType::Complex) if left.is_numeric() => vec![class(KnownClass::Complex)],
            (left, right) if left.is_numeric() && right.is_numeric() => {
                let mut types = vec![class(KnownClass::Float)];
                if left == RustType::Number || right == RustType::Number {
                    types.extend([target, value, class(KnownClass::Int)]);
                }
                types
            }
            _ => return None,
        })
    }

    // Report whether `binding` binds a function, a class or another value
    // that no cell holds: anything but an assignment to a name or a
    // parameter.
    fn function_binding(binding: &Binding) -> bool {
        matches!(binding, Binding::Other)
    }

    // Visit an assigned value. A generator may be assigned to a variable,
    // but not unpacked or assigned to several targets.
    fn visit_assigned(&mut self, targets: &[Expr], value: &'a Expr) {
        if let [Expr::Name(target)] = targets {
            self.holders.insert(value.range());
            self.check_generator_binding(target, value);
        }
        for target in targets {
            self.check_unpacking(target, value);
        }
        self.visit_expr(value);
    }

    // A variable's storage holds a generator or an `Iterable` only if every
    // value bound to the variable is one of them, since no tagged value holds
    // either. Functions can also bind it through `global` and `nonlocal`.
    fn check_generator_binding(&mut self, target: &ExprName, value: &Expr) {
        let Some(handle) = self.handle(value) else {
            return;
        };
        let own = [target.range()];
        let targets = self.rebound[self.module]
            .find(self.model, target)
            .map_or(&own[..], |(_, bindings)| bindings);
        let mixed = targets
            .iter()
            .flat_map(|&target| closure::binding_values(self.model, self.parsed, target))
            .any(|value| value.and_then(|value| self.handle(value)).is_none());
        if mixed {
            let kind = if handle == RustType::Iterable {
                "an `Iterable` value"
            } else {
                "a generator"
            };
            let construct = format!(
                "variable `{}` that holds {kind} and another value",
                target.id
            );
            self.unsupported(target.range(), &Unsupported::new(construct, false));
        }
    }

    // The representation of a generator or an `Iterable`, which only
    // holders take.
    fn handle(&self, expr: &Expr) -> Option<RustType> {
        let ty = expr.inferred_type(self.model)?;
        self.rust_type(ty)
            .ok()
            .filter(|ty| matches!(ty, RustType::Generator | RustType::Iterable))
    }

    fn unsupported(&mut self, range: TextRange, unsupported: &Unsupported) {
        self.report.add(
            self.model.file(),
            range,
            "unsupported-syntax",
            unsupported.message(),
        );
    }

    // Point at a compound statement's keyword rather than its whole body.
    fn head(&self, stmt: &Stmt) -> TextRange {
        let compound = matches!(
            stmt,
            Stmt::For(_) | Stmt::While(_) | Stmt::Try(_) | Stmt::With(_) | Stmt::Match(_)
        );
        if let Stmt::ClassDef(class) = stmt {
            return class.name.range();
        }
        if !compound {
            return stmt.range();
        }
        let rest = &self.source[stmt.range()];
        let keyword = rest
            .split(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or(rest);
        TextRange::at(stmt.start(), keyword.text_len())
    }

    fn add(&mut self, node: impl Ranged, code: &'static str, reason: &str) {
        let text = &self.source[node.range()];
        let message = format!("`{text}` {reason}")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        self.report
            .add(self.model.file(), node.range(), code, message);
    }

    // A union value is stored as an `Option` or a tagged `Value`, which
    // arithmetic, ordering, indexing, methods and iteration do not accept.
    // ty narrows a union before most such uses, so this reports the rest.
    fn check_union(&mut self, expr: &Expr) {
        if !self.typed {
            return;
        }
        let db = self.model.db();
        let Some(ty) = expr.inferred_type(self.model) else {
            return;
        };
        let several = match self.rust_type(ty) {
            Ok(RustType::Optional(_) | RustType::Value) => true,
            // A union of classes with a common base.
            Ok(RustType::Object(_)) => matches!(ty, Type::Union(_)),
            _ => false,
        };
        if !several {
            return;
        }
        let kind = if rust_type::is_type_variable(db, ty) {
            "type variable"
        } else {
            "union"
        };
        let reason = format!(
            "has {kind} type {} where it needs one type",
            ty.display(db, &self.environment)
        );
        self.add(expr, "unsupported-union", &reason);
    }

    fn check_operands(&mut self, expr: &Expr) {
        match expr {
            Expr::BinOp(binary) => {
                self.check_union(&binary.left);
                self.check_union(&binary.right);
                self.check_operator(binary);
            }
            Expr::UnaryOp(unary) if unary.op != UnaryOp::Not => {
                self.check_union(&unary.operand);
                self.check_unary(expr, unary);
            }
            Expr::Compare(compare) => {
                for (index, operand) in compare.operands.iter().enumerate() {
                    let left = index.checked_sub(1).map(|index| compare.ops[index]);
                    let right = compare.ops.get(index).copied();
                    let ordered = [left, right]
                        .into_iter()
                        .flatten()
                        .any(|op| matches!(op, CmpOp::Lt | CmpOp::LtE | CmpOp::Gt | CmpOp::GtE));
                    if ordered || matches!(left, Some(CmpOp::In | CmpOp::NotIn)) {
                        self.check_union(operand);
                    }
                }
                self.check_comparison(compare);
                self.check_membership(compare);
            }
            Expr::Subscript(subscript) => self.check_union(&subscript.value),
            Expr::Attribute(attribute) => self.check_union(&attribute.value),
            Expr::Call(call)
                if ["len", "abs", "round", "complex"]
                    .iter()
                    .any(|name| analysis::builtin(self.model, &call.func, name)) =>
            {
                for arg in &call.arguments.args {
                    self.check_union(arg);
                }
                if analysis::builtin(self.model, &call.func, "abs") {
                    self.check_abs(expr, call);
                }
            }
            _ => {}
        }
    }

    // A set element must hash, and the runtime hashes only some types.
    fn check_hashable(&mut self, expr: &Expr) {
        if !self.typed {
            return;
        }
        let kind = |validator: &Self, expr: &Expr| {
            expr.inferred_type(validator.model)
                .and_then(|ty| validator.rust_type(ty).ok())
        };
        let is_set =
            |validator: &Self, expr: &Expr| kind(validator, expr).is_some_and(RustType::is_set);
        let method = |call: &ExprCall, names: &[&str]| match call.func.as_ref() {
            Expr::Attribute(attr) => {
                names.contains(&attr.attr.as_str()) && is_set(self, &attr.value)
            }
            _ => false,
        };
        let checks: Vec<(&Expr, Member)> = match expr {
            Expr::Set(set) => set.elts.iter().map(|elt| (elt, Member::Element)).collect(),
            Expr::SetComp(comprehension) => vec![(&*comprehension.elt, Member::Element)],
            Expr::Compare(compare) => compare
                .ops
                .iter()
                .zip(compare.operands.windows(2))
                .filter(|(op, pair)| {
                    matches!(op, CmpOp::In | CmpOp::NotIn) && is_set(self, &pair[1])
                })
                .map(|(_, pair)| (&pair[0], Member::Needle))
                .collect(),
            Expr::Call(call) if method(call, &["add"]) => args(call, Member::Element),
            Expr::Call(call) if method(call, &["discard", "remove"]) => args(call, Member::Needle),
            _ => Vec::new(),
        };
        let db = self.model.db();
        for (value, role) in checks {
            let Some(ty) = value.inferred_type(self.model) else {
                continue;
            };
            if self.type_error(value).is_some() {
                continue;
            }
            let display = ty.display(db, &self.environment);
            let hashable = rust_type::hashable(db, &self.environment, self.class_scope(), ty);
            match role {
                // `CPython` looks up a set as the equal frozenset.
                Member::Needle if kind(self, value) == Some(RustType::Set) => {}
                Member::Element | Member::Needle if !hashable => {
                    let reason = format!("has type {display}, which is not provably hashable");
                    self.add(value, "unhashable-type", &reason);
                }
                Member::Element | Member::Needle => {}
            }
        }
    }

    // Report an import the program cannot include, and whether it was
    // rejected.
    fn import(&mut self, name: Option<&str>, level: u32, range: TextRange) -> bool {
        let unsupported = match self.program.source(self.module, name, level) {
            Source::Inert | Source::FirstParty => return false,
            Source::Unresolved => return true,
            Source::Entry => Unsupported::new("importing the entry module", false),
            Source::Stub(name) => {
                Unsupported::new(format!("importing `{name}` from a stub file"), false)
            }
            Source::Skipped(name) => unparsable(&name),
            Source::External(name) => Unsupported::new(
                format!("importing `{name}` from outside the source root"),
                true,
            ),
        };
        self.unsupported(range, &unsupported);
        true
    }

    fn first_party_import(&mut self, import: &StmtImportFrom) {
        let source = self
            .model
            .resolve_module(import.module.as_deref(), import.level)
            .and_then(|module| module.file(self.model.db()))
            .and_then(|file| self.program.module_index(file));
        for alias in &import.names {
            if source.is_some_and(|module| self.tainted_global(module, &alias.name)) {
                let name = alias.asname.as_ref().unwrap_or(&alias.name);
                self.tainted.insert(name.range());
                self.tainted.insert(alias.range());
            } else {
                if !source.is_some_and(|source| self.program.names_alias(source, &alias.name)) {
                    self.check_imported(alias);
                }
                let ty = alias.inferred_type(self.model);
                self.check_outside(alias.range(), ty, source, &alias.name);
            }
        }
    }

    // A name that `from` imports from a first-party module becomes a value of
    // the importing module, unless it is a function or a module. ty reports a
    // name the module lacks.
    fn check_imported(&mut self, alias: &Alias) {
        let db = self.model.db();
        let Some(ty) = alias.inferred_type(self.model) else {
            return;
        };
        if let Type::ModuleLiteral(literal) = ty
            && self.program.skips(db, literal.module(db))
        {
            let name = alias.asname.as_ref().unwrap_or(&alias.name);
            self.tainted.insert(name.range());
            self.tainted.insert(alias.range());
            self.unsupported(alias.range(), &unparsable(literal.module(db).name(db)));
            return;
        }
        if let Type::ModuleLiteral(literal) = ty
            && program::stub(db, literal.module(db))
            && literal.module(db).file(db) != Some(self.program.export_stub)
        {
            let name = literal.module(db).name(db);
            let construct = format!("importing `{name}` from a stub file");
            self.unsupported(alias.range(), &Unsupported::new(construct, false));
            return;
        }
        if matches!(
            ty,
            Type::ModuleLiteral(_) | Type::FunctionLiteral(_) | Type::Dynamic(_)
        ) || analysis::aliases::is_type_object(self.model, ty)
            || self.rust_type(ty).is_ok()
            || matches!(self.classes.exact(self.model, ty, None), Some((_, true)))
        {
            return;
        }
        let reason = format!("has type {}", ty.display(db, &self.environment));
        let message = format!("`{}` {reason}", alias.name);
        self.report.add(
            self.model.file(),
            alias.range(),
            "unsupported-type",
            message,
        );
    }

    // An inert import binds no native value other than `TYPE_CHECKING`, so
    // only a type, a function or a name the strict gate rejects by its type
    // can be imported.
    fn check_inert(&mut self, import: &StmtImportFrom, alias: &Alias) {
        if program::imports_type_checking(import, alias) {
            return;
        }
        let Some(ty) = alias.inferred_type(self.model) else {
            return;
        };
        if matches!(ty, Type::ModuleLiteral(_) | Type::FunctionLiteral(_))
            || self.rust_type(ty).is_err()
        {
            return;
        }
        let construct = format!(
            "importing the value `{}` from `{}`",
            alias.name,
            import.module.as_deref().unwrap_or_default()
        );
        self.unsupported(alias.range(), &Unsupported::new(construct, false));
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        self.tainted.insert(name.range());
    }

    // Direct callee names and module qualifiers don't need scalar
    // mappings. Any other expression that yields a module, such as
    // `__import__("m")`, is a module value and is checked.
    fn visit_callee(&mut self, callee: &'a Expr) {
        match callee {
            Expr::Name(_) => {}
            Expr::Subscript(_) if self.generic_class(callee).is_some() => {}
            Expr::Attribute(attr) if self.object_attribute(attr, true) => {}
            Expr::Attribute(attr) => {
                let qualifier = matches!(attr.value.as_ref(), Expr::Name(_) | Expr::Attribute(_))
                    && matches!(
                        attr.value.inferred_type(self.model),
                        Some(Type::ModuleLiteral(_))
                    );
                if !qualifier && !bytes::class_method(self.model, callee) {
                    self.visit_expr(&attr.value);
                }
            }
            other => self.visit_expr(other),
        }
    }

    // Visit a call's arguments. The emitter passes keyword arguments and
    // `**` mappings to the program's own functions and to the functions that
    // a variable, a container or a class holds, and `print`'s `sep`, `end` and
    // `flush`, and reports the others.
    fn visit_call_arguments(&mut self, call: &'a ExprCall, print: bool) {
        let own = self.own_function(&call.func);
        let raisable = self.check_exception_call(call);
        let matches = self.check_group_call(call);
        // A function that a parameter, a variable or a container holds receives
        // the arguments that an own function does, but an exception also keeps
        // those of its class.
        let passed = own && !raisable
            || self.program.function_read(self.module, &call.func) == FunctionRead::Stored
                && call
                    .func
                    .inferred_type(self.model)
                    .is_some_and(|ty| matches!(self.rust_type(ty), Ok(RustType::Function)));
        // A decorated method takes keywords and unpacked arguments as a stored
        // function does.
        let decorated =
            matches!(call.func.as_ref(), Expr::Attribute(attr) if self.reads_decorated(attr));
        let forwards = own || passed || decorated;
        // The emitter spreads starred arguments only into `print`, exceptions
        // and the functions that forward them.
        if !forwards && !raisable && !analysis::builtin(self.model, &call.func, "print") {
            for arg in call
                .arguments
                .args
                .iter()
                .filter(|arg| arg.is_starred_expr())
            {
                self.unsupported(arg.range(), &syntax::starred_argument());
            }
        }
        let consumes = self.consumes_arguments(call);
        // `iter` and `next` take a generator that a name holds, without
        // consuming its items in the call.
        let takes = ["iter", "next"]
            .iter()
            .any(|name| analysis::builtin(self.model, &call.func, name));
        let ordering = ["min", "max", "sorted"]
            .iter()
            .any(|name| analysis::builtin(self.model, &call.func, name));
        match call.arguments.args.as_ref() {
            [iterable] if ordering => self.visit_ordered_iterable(iterable),
            _ if matches => {}
            args => {
                for arg in args {
                    if consumes || passed || takes {
                        self.holders.insert(arg.range());
                    }
                    match arg {
                        Expr::Generator(generator) if consumes => {
                            self.visit_consumed(arg, generator);
                        }
                        _ if passed || raisable && self.function_value(arg) => {
                            self.visit_own_argument(arg);
                        }
                        _ if consumes && self.visit_iterable_source(arg) => {}
                        _ => self.visit_expr(arg),
                    }
                }
            }
        }
        let builtin = self.builtin_keywords(&call.func);
        for keyword in &call.arguments.keywords {
            let accepted = match &keyword.arg {
                Some(name) if print => matches!(name.as_str(), "sep" | "end" | "flush"),
                Some(name) if builtin.contains(&name.as_str()) => true,
                _ => forwards,
            };
            if accepted && builtin.contains(&"key") && keyword.arg.as_deref() == Some("key") {
                self.visit_key(&keyword.value);
            } else if accepted && (own || passed) && keyword.arg.is_some() {
                self.holders.insert(keyword.value.range());
                self.visit_own_argument(&keyword.value);
            } else if accepted || raisable {
                self.visit_expr(&keyword.value);
            } else {
                self.visit_keyword(keyword);
            }
        }
    }

    // The keyword arguments that the emitter accepts for a builtin function
    // or method callee.
    fn builtin_keywords(&self, callee: &Expr) -> &'static [&'static str] {
        let builtin = |name| analysis::builtin(self.model, callee, name);
        if builtin("min") || builtin("max") {
            &["default", "key"]
        } else if builtin("sorted") || self.list_sort(callee) {
            &["reverse", "key"]
        } else if builtin("bytes") {
            bytes::parameters(None, "bytes").unwrap_or_default()
        } else if let Expr::Attribute(attr) = callee {
            bytes::parameters(self.receiver(attr), &attr.attr).unwrap_or_default()
        } else {
            &[]
        }
    }

    // Check the `key` function of an ordering call: `None`, a function, or
    // a lambda, whose parameter types ty infers from the values.
    fn visit_key(&mut self, key: &'a Expr) {
        let Expr::Lambda(lambda) = key else {
            if !matches!(key, Expr::NoneLiteral(_)) {
                self.visit_function_value(key);
            }
            return;
        };
        // The key takes one argument, and the others take their defaults.
        let single = lambda.parameters.as_deref().is_some_and(|parameters| {
            let positional = parameters.posonlyargs.iter().chain(&parameters.args);
            let required = positional
                .clone()
                .filter(|parameter| parameter.default.is_none())
                .count();
            positional.count() >= 1 && required <= 1
        });
        if single || !simple_parameters(lambda) {
            self.visit_function_value(key);
        } else {
            let construct = "`key` lambda without exactly one positional parameter";
            self.unsupported(key.range(), &Unsupported::new(construct, false));
            self.untyped(|validator| validator.visit_expr(&lambda.body));
        }
    }

    // Report whether an expression defines or names a function that a call can
    // pass as a value: a lambda, a function the program defines, or a builtin
    // function, class or method, which the emitter calls as a call of it does.
    fn function_value(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Lambda(_) => true,
            Expr::Name(name) if analysis::builtin(self.model, expr, &name.id) => matches!(
                expr.inferred_type(self.model),
                Some(Type::FunctionLiteral(_) | Type::ClassLiteral(_))
            ),
            Expr::Attribute(attr) if analysis::builtin_class(self.model, &attr.value).is_some() => {
                true
            }
            _ => {
                matches!(
                    expr.inferred_type(self.model),
                    Some(Type::FunctionLiteral(_))
                ) && !self.own_method(expr)
                    && self.own_function(expr)
            }
        }
    }

    // Check an argument of the program's own function. ty passes a `range`
    // or a dict view only to an `Iterable` parameter or a type variable, and
    // the emitter reports the latter.
    fn visit_own_argument(&mut self, arg: &'a Expr) {
        if !self.visit_iterable_source(arg) {
            self.visit_function_value(arg);
        }
    }

    fn visit_expression_statement(&mut self, value: &'a Expr) {
        match value {
            Expr::Yield(item) => {
                if let Some(item) = &item.value {
                    self.visit_expr(item);
                }
            }
            Expr::YieldFrom(delegation) => {
                if self.uniterable_object(&delegation.value) {
                    self.unsupported(
                        delegation.value.range(),
                        &Unsupported::new("iterating over an object", false),
                    );
                }
                self.holders.insert(delegation.value.range());
                if !self.visit_iterable_source(&delegation.value) {
                    self.visit_expr(&delegation.value);
                }
            }
            _ => {
                // A generator that the program drops never starts.
                if value.is_call_expr() {
                    self.holders.insert(value.range());
                }
                self.visit_expr(value);
            }
        }
    }

    // Check a returned value, which a function that returns an `Iterable`
    // may give as a `range` or a dict view.
    fn visit_returned(&mut self, value: &'a Expr) {
        if !value.is_none_literal_expr()
            && let Some((def, _)) = self.enclosing.last()
            && analysis::yields(def)
        {
            let construct = "returning a value from a function that yields";
            self.unsupported(value.range(), &Unsupported::new(construct, false));
        }
        self.holders.insert(value.range());
        let returns = self
            .enclosing
            .last()
            .and_then(|(def, _)| def.returns.as_deref());
        let iterable =
            returns.is_some_and(|returns| self.handle(returns) == Some(RustType::Iterable));
        if self.defers() {
            if analysis::builtin(self.model, value, "NotImplemented") {
                return;
            }
            if let Some(function) = analysis::classes::overridden(self.model, value) {
                self.deferred.insert(function.range());
            }
        }
        if !(iterable && self.visit_iterable_source(value)) {
            self.visit_expr(value);
        }
    }

    fn iterable_source(&self, value: &Expr) -> bool {
        self.dict_view(value).is_some()
            || value
                .as_call_expr()
                .is_some_and(|call| analysis::builtin(self.model, &call.func, "range"))
    }

    // Check a `range` or a dict view, which becomes an `Iterable` where the
    // code passes or returns it, and report whether `value` is one.
    fn visit_iterable_source(&mut self, value: &'a Expr) -> bool {
        if let Expr::Call(call) = value
            && analysis::builtin(self.model, &call.func, "range")
        {
            self.check_syntax(value);
            self.visit_arguments(&call.arguments);
        } else if let Some(dict) = self.dict_view(value) {
            self.visit_expr(dict);
        } else {
            return false;
        }
        true
    }

    // Check a function that a call passes as a value.
    fn visit_function_value(&mut self, expr: &'a Expr) {
        if expr.is_lambda_expr() || !self.function_value(expr) {
            self.visit_expr(expr);
        }
    }

    // Check a name or an attribute that reads a function by the name its
    // `def` binds, and report whether `expr` is one.
    fn named_function(&mut self, expr: &Expr) -> bool {
        let named = match expr {
            Expr::Name(name) => name.ctx.is_load(),
            Expr::Attribute(attr) => attr.ctx.is_load(),
            _ => false,
        };
        if !named
            || !matches!(
                expr.inferred_type(self.model),
                Some(Type::FunctionLiteral(_))
            )
            || self.program.function_read(self.module, expr) == FunctionRead::Stored
        {
            return false;
        }
        if !self.function_value(expr) {
            let construct = "a function the program does not define as a value";
            self.unsupported(expr.range(), &Unsupported::new(construct, true));
        }
        true
    }

    // Check a lambda whose parameters take the types ty infers from where
    // it is passed. ty types a variadic parameter's elements, and a
    // parameter that only its default sets, as `Unknown`.
    fn visit_lambda(&mut self, lambda: &'a ExprLambda) {
        let mut typed = true;
        if let Some(parameters) = lambda.parameters.as_deref() {
            for parameter in parameters.iter_non_variadic_params() {
                if let Some(default) = &parameter.default {
                    self.visit_expr(default);
                }
            }
            for parameter in parameters {
                let variadic = parameter.is_variadic();
                let parameter = parameter.as_parameter();
                let error = if variadic {
                    self.collection_error(parameter)
                } else {
                    self.type_error_of(parameter.inferred_type(self.model))
                };
                if self.typed
                    && let Some((code, reason)) = error
                {
                    self.add(parameter, code, &reason);
                    typed = false;
                }
            }
        }
        if typed && !simple_parameters(lambda) {
            let construct = "lambda with variadic or keyword-only parameters";
            self.unsupported(lambda.range(), &Unsupported::new(construct, false));
            typed = false;
        }
        if typed {
            self.visit_expr(&lambda.body);
        } else {
            self.untyped(|validator| validator.visit_expr(&lambda.body));
        }
    }

    // The type error of the tuple or dict that a variadic parameter collects.
    fn collection_error(&self, parameter: &Parameter) -> Option<(&'static str, String)> {
        let ty = parameter.inferred_type(self.model);
        match ty {
            Some(ty) if self.dynamic_elements(ty) => {
                let ty = ty.display(self.model.db(), &self.environment);
                Some(("dynamic-type", format!("has type {ty}")))
            }
            _ => self.type_error_of(ty),
        }
    }

    // Report whether a tuple or dict that a variadic parameter collects has
    // elements of a dynamic type.
    fn dynamic_elements(&self, ty: Type<'_>) -> bool {
        let db = self.model.db();
        // `P.kwargs` has the bound `dict[str, Any]`, but its values are tagged.
        if rust_type::is_param_spec_attribute(db, ty) {
            return false;
        }
        [KnownClass::Tuple, KnownClass::Dict]
            .into_iter()
            .find_map(|class| ty.known_specialization(db, &self.environment, class))
            .is_some_and(|specialization| {
                specialization
                    .types(db)
                    .iter()
                    .any(|&ty| rust_type::contains_dynamic(db, ty))
            })
    }

    fn list_sort(&self, callee: &Expr) -> bool {
        let Expr::Attribute(attr) = callee else {
            return false;
        };
        attr.attr.as_str() == "sort"
            && attr
                .value
                .inferred_type(self.model)
                .is_some_and(|ty| self.rust_type(ty) == Ok(RustType::List))
    }

    // Report whether each identity comparison in `expr` that lacks `None` has
    // an object on a side.
    fn compares_object(&self, expr: &Expr) -> bool {
        let Expr::Compare(compare) = expr else {
            return false;
        };
        let object = |ty| matches!(ty, RustType::Object(_) | RustType::Exception);
        let operand = |operand: &Expr| {
            let ty = operand.inferred_type(self.model);
            let ty = ty.and_then(|ty| self.rust_type(ty).ok());
            match ty {
                Some(RustType::Optional(inner)) => object(*inner),
                ty => ty.is_some_and(object),
            }
        };
        compare
            .ops
            .iter()
            .zip(compare.operands.windows(2))
            .all(|(op, pair)| {
                !matches!(op, CmpOp::Is | CmpOp::IsNot)
                    || pair.iter().any(Expr::is_none_literal_expr)
                    || pair.iter().any(operand)
            })
    }

    // Report whether a callee is a method of an object or a class of the
    // program.
    fn own_method(&self, callee: &Expr) -> bool {
        if self.is_object_instance(callee) {
            return true;
        }
        let Expr::Attribute(attr) = callee else {
            return false;
        };
        if self.holds_function(attr) || self.reads_decorated(attr) {
            return false;
        }
        analysis::is_super(self.model, &attr.value)
            || attr
                .value
                .inferred_type(self.model)
                .is_some_and(|ty| self.classes.exact(self.model, ty, self.class).is_some())
    }

    // Reject an object assigned where a `Callable` annotation declares the
    // name, as the emitter has no function that holds an object.
    fn callable_assignment(&mut self, annotation: &Expr, value: &Expr) {
        if analysis::callable_annotation(self.model, annotation).is_some()
            && self.is_object_instance(value)
        {
            let construct = "an object where a `Callable` is expected";
            self.unsupported(value.range(), &Unsupported::new(construct, false));
        }
    }

    // Report whether a callee names, directly or through its module, a
    // function the program defines.
    fn own_function(&self, callee: &Expr) -> bool {
        if self.generic_class(callee).is_some() || self.own_method(callee) {
            return true;
        }
        let named = match callee {
            Expr::Name(_) => true,
            Expr::Attribute(attr) => matches!(
                attr.value.inferred_type(self.model),
                Some(Type::ModuleLiteral(_))
            ),
            _ => false,
        };
        let db = self.model.db();
        let Some(ty @ Type::FunctionLiteral(_)) = callee.inferred_type(self.model) else {
            return false;
        };
        named
            && self.program.function_read(self.module, callee) != FunctionRead::Stored
            && ty
                .definition(db, &self.environment)
                .and_then(|definition| definition.definition())
                .is_some_and(|definition| self.program.module_index(definition.file(db)).is_some())
    }

    // Check code whose names have no usable types, such as a lambda body,
    // for syntax only.
    fn untyped(&mut self, visit: impl FnOnce(&mut Self)) {
        let typed = self.typed;
        self.typed = false;
        visit(self);
        self.typed = typed;
    }

    // An overload signature has no native code, so of what runs when Python
    // defines it, only the check that its defaults are bound can have an effect.
    fn overload_signature(&mut self, def: &StmtFunctionDef) {
        for decorator in decorators::running(self.model, def) {
            // In a class body these only choose how Python binds the method.
            let binds = self.class_body
                && ["staticmethod", "classmethod"]
                    .iter()
                    .any(|name| analysis::builtin(self.model, &decorator.expression, name));
            if !binds && !decorators::is_overload(self.model, decorator) {
                let unsupported = Unsupported::new("a decorator on an overload signature", false);
                self.unsupported(decorator.range(), &unsupported);
            }
        }
        for parameter in def.parameters.iter_non_variadic_params() {
            let default = parameter.default.as_deref();
            if let Some(default) = default.filter(|default| !inert_default(default)) {
                let construct = "this default of an overload signature";
                self.unsupported(default.range(), &Unsupported::new(construct, false));
            }
        }
    }

    fn function(&mut self, stmt: &'a Stmt, def: &'a StmtFunctionDef, top_level: bool) {
        // The implementation that follows an overload signature is the function.
        if decorators::overload(self.model, def) {
            self.overload_signature(def);
            return;
        }
        let marked = exports::marked(self.program, self.module, def);
        let unsupported = if marked {
            syntax::function(def)
        } else {
            syntax::statement(stmt)
        };
        if let Some(unsupported) = unsupported {
            self.unsupported(def.name.range(), &unsupported);
        }
        if decorators::decorated(self.program, self.module, def) {
            self.decorated_function(def, top_level);
        }
        if self.in_method {
            self.unsupported(def.name.range(), &Unsupported::new("nested function", true));
        } else if let Some(outer) = self.enclosing.last().map(|(outer, _)| *outer) {
            self.nested(outer, def);
        } else if !self.functions.insert(def.name.as_str()) {
            let construct = format!("redefinition of function `{}`", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        } else if self.imported.contains(def.name.as_str()) {
            let construct = format!("function `{}` with the name of an import", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        } else if marked && !top_level {
            let construct = "export marker on a function defined in a block";
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        }
        self.signature(def, None);
        self.enclosing.push((def, HashSet::new()));
        self.body(def);
        self.enclosing.pop();
    }

    // Check the decorators that run when a `def` runs. The emitter calls them
    // once, when the module runs, so the def must be a statement of the module
    // and its value must be one that the runtime can hold.
    fn decorated_function(&mut self, def: &'a StmtFunctionDef, top_level: bool) {
        let construct = if !top_level && self.enclosing.is_empty() {
            Some("decorator on a function defined in a block")
        } else if !top_level {
            Some("decorator on a nested function")
        } else if analysis::yields(def) {
            Some("decorator on a generator function")
        } else {
            None
        };
        let running = decorators::running(self.model, def);
        if let Some(construct) = construct {
            let unsupported = Unsupported::new(construct, false);
            self.unsupported(running[0].range(), &unsupported);
        }
        for decorator in running {
            if !exports::marker(self.program, self.model, &decorator.expression) {
                self.visit_expr(&decorator.expression);
            }
        }
    }

    // Check a function defined in the scope of `outer`, which the emitter
    // calls directly with the values it reads from the functions around it.
    // It checks the reads of the names `outer` binds, including those of the
    // functions nested in it, which run only after its `def` has.
    fn nested(&mut self, outer: &'a StmtFunctionDef, def: &'a StmtFunctionDef) {
        let redefined = self
            .enclosing
            .last_mut()
            .is_some_and(|(_, names)| !names.insert(def.name.as_str()));
        if redefined {
            let construct = format!("redefinition of function `{}`", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        } else if imported(self.model, &outer.body).contains(def.name.as_str()) {
            let construct = format!("function `{}` with the name of an import", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        }
        if exports::marked(self.program, self.module, def) {
            let construct = "export marker on a nested function";
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        }
        for free in closure::free_names(self.model, self.parsed, def) {
            if free.binder != Some(outer.range()) {
                continue;
            }
            let name = &free.name.id;
            let bindings = closure::outer_bindings(outer, &free);
            let unsupported = if free.bindings.iter().any(|&binding| imports(outer, binding)) {
                let construct = format!("closure over `{name}`, which `{}` imports", outer.name);
                Unsupported::new(construct, false)
            } else if closure::fixed(outer, def, &free) {
                continue;
            } else if bindings.is_empty()
                || bindings
                    .iter()
                    .any(|binding| Self::function_binding(binding))
            {
                let construct = if closure::deletes(&outer.body, name) {
                    format!("closure over `{name}`, which `{}` deletes", outer.name)
                } else if bindings.len() > 1 {
                    format!("closure over `{name}`, which `{}` rebinds", outer.name)
                } else {
                    format!(
                        "closure over `{name}`, which `{}` binds in a block or after the `def`",
                        outer.name
                    )
                };
                Unsupported::new(construct, false)
            } else {
                // ty types the read with every binding that can reach it.
                continue;
            };
            self.unsupported(free.name.range(), &unsupported);
        }
    }

    fn body(&mut self, def: &'a StmtFunctionDef) {
        let class_body = mem::replace(&mut self.class_body, false);
        self.visit_parameters(&def.parameters);
        self.parameters = ParameterKind::Plain;
        // The clause unbinds its exception before the body may run.
        let clauses = mem::take(&mut self.clauses);
        if let Some(returns) = &def.returns
            && !analysis::never(self.model, returns)
        {
            self.visit_annotation(returns);
        }
        self.visit_body(&def.body);
        if analysis::yields(def) {
            self.check_resumed(def);
        }
        self.unproven(Some(&def.parameters), &def.body);
        self.class_body = class_body;
        self.clauses = clauses;
    }

    // Check a function defined in a class body. The class check covers how
    // the class binds it and its decorators.
    fn method(&mut self, def: &'a StmtFunctionDef, role: Role) {
        if let Some(unsupported) = syntax::function(def) {
            self.unsupported(def.name.range(), &unsupported);
        }
        // Python passes the instance or the class as the first parameter of
        // any method but a static one, and ty infers its type.
        let implicit = def
            .parameters
            .posonlyargs
            .iter()
            .chain(&def.parameters.args)
            .next()
            .filter(|_| role != Role::Static);
        if let Some(default) = implicit.and_then(|param| param.default.as_deref()) {
            let construct = "default value of an instance or class parameter";
            self.unsupported(default.range(), &Unsupported::new(construct, false));
        }
        self.parameters = if def.name.as_str() == <&str>::from(Dunder::Exit) {
            ParameterKind::Exit
        } else {
            ParameterKind::Plain
        };
        self.signature(def, implicit.map(|param| param.parameter.name.range()));
        if role != Role::Static {
            let mut supers = classes::Supers::new(self.model);
            supers.visit_body(&def.body);
            self.supers.extend(supers.found);
        }
        let in_method = mem::replace(&mut self.in_method, true);
        self.enclosing.push((def, HashSet::new()));
        self.body(def);
        self.enclosing.pop();
        self.in_method = in_method;
    }

    // An implicit instance or class parameter needs no annotation.
    fn signature(&mut self, def: &'a StmtFunctionDef, implicit: Option<TextRange>) {
        if def.returns.is_none() {
            self.report.add(
                self.model.file(),
                def.name.range(),
                "missing-annotation",
                format!("unannotated return for `{}`", def.name),
            );
        }
        for param in def.parameters.iter_non_variadic_params() {
            let annotation = param.parameter.annotation.as_deref();
            if implicit == Some(param.parameter.name.range()) {
                continue;
            }
            if annotation.is_none() {
                self.report.add(
                    self.model.file(),
                    param.parameter.name.range(),
                    "missing-annotation",
                    format!("unannotated parameter `{}`", param.parameter.name),
                );
            }
            if annotation.is_none_or(|annotation| self.annotation_error(annotation)) {
                self.tainted.insert(param.parameter.name.range());
            }
        }
        for (param, stars) in [(&def.parameters.vararg, "*"), (&def.parameters.kwarg, "**")] {
            let Some(param) = param else {
                continue;
            };
            if param.annotation.is_none() {
                self.report.add(
                    self.model.file(),
                    param.name.range(),
                    "missing-annotation",
                    format!("unannotated parameter `{stars}{}`", param.name),
                );
                self.tainted.insert(param.name.range());
            } else if self.collection_error(param).is_some() {
                self.tainted.insert(param.name.range());
            }
        }
    }
}

// The `break`, `continue` and `return` statements in `body` that leave it. A
// loop or a function in `body` takes the jumps of its own.
fn leaving_jumps(body: &[Stmt]) -> Vec<(TextRange, &'static str)> {
    struct Jumps {
        found: Vec<(TextRange, &'static str)>,
        loops: usize,
    }
    impl<'a> Visitor<'a> for Jumps {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                Stmt::For(StmtFor { body, orelse, .. })
                | Stmt::While(StmtWhile { body, orelse, .. }) => {
                    self.loops += 1;
                    self.visit_body(body);
                    self.loops -= 1;
                    self.visit_body(orelse);
                }
                Stmt::Break(_) if self.loops == 0 => self.found.push((stmt.range(), "break")),
                Stmt::Continue(_) if self.loops == 0 => self.found.push((stmt.range(), "continue")),
                Stmt::Return(_) => self.found.push((stmt.range(), "return")),
                _ => visitor::walk_stmt(self, stmt),
            }
        }
    }
    let mut jumps = Jumps {
        found: Vec::new(),
        loops: 0,
    };
    jumps.visit_body(body);
    jumps.found
}

// Report whether a lambda takes only positional parameters.
fn simple_parameters(lambda: &ExprLambda) -> bool {
    lambda.parameters.as_deref().is_none_or(|parameters| {
        parameters.kwonlyargs.is_empty()
            && parameters.vararg.is_none()
            && parameters.kwarg.is_none()
    })
}

// Report whether values of `ty` hold no other values that ty types, so a
// value of a literal type acts as any other of its kind.
fn scalar(ty: RustType) -> bool {
    match ty {
        RustType::Optional(inner) => scalar(*inner),
        RustType::String | RustType::Bytes | RustType::None => true,
        _ => ty.is_numeric(),
    }
}

// Report whether an import directly in the body of `outer` binds a name.
fn imports(outer: &StmtFunctionDef, binding: TextRange) -> bool {
    outer.body.iter().any(|stmt| {
        matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_))
            && stmt.range().contains_range(binding)
    })
}

fn unparsable(name: &str) -> Unsupported {
    let construct = format!("importing `{name}`, which does not parse,");
    Unsupported::new(construct, false)
}

// The names that the imports in `body` bind in its scope, including those in
// blocks but not in functions.
fn imported<'a>(model: &SemanticModel, body: &'a [Stmt]) -> HashSet<&'a str> {
    let mut names = HashSet::new();
    for stmt in program::import_statements(body, program::Reach::Namespace) {
        if analysis::unreachable(model, stmt.range()) {
            continue;
        }
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    let bound = alias.asname.as_ref().map_or_else(
                        || alias.name.split('.').next().unwrap_or_default(),
                        |name| name.as_str(),
                    );
                    names.insert(bound);
                }
            }
            Stmt::ImportFrom(import) => {
                for alias in &import.names {
                    names.insert(alias.asname.as_ref().unwrap_or(&alias.name).as_str());
                }
            }
            _ => {}
        }
    }
    names
}

// The names that `expr` reads or binds, as `ctx` says, including in its
// comprehensions.
fn names(expr: &Expr, ctx: ExprContext) -> HashSet<&str> {
    struct Names<'e>(ExprContext, HashSet<&'e str>);
    impl<'e> Visitor<'e> for Names<'e> {
        fn visit_expr(&mut self, expr: &'e Expr) {
            if let Expr::Name(name) = expr
                && name.ctx == self.0
            {
                self.1.insert(name.id.as_str());
            }
            visitor::walk_expr(self, expr);
        }
    }
    let mut names = Names(ctx, HashSet::new());
    names.visit_expr(expr);
    names.1
}

// The operands whose types an expression's own type derives from. A call
// derives from its arguments and its receiver, not from its callee.
fn operands(expr: &Expr) -> Vec<&Expr> {
    struct Children<'e>(Vec<&'e Expr>);
    impl<'e> Visitor<'e> for Children<'e> {
        fn visit_expr(&mut self, expr: &'e Expr) {
            self.0.push(expr);
        }
    }
    let mut children = Children(Vec::new());
    match expr {
        Expr::Call(call) => {
            if let Expr::Attribute(attr) = call.func.as_ref() {
                children.0.push(&attr.value);
            }
            children.visit_arguments(&call.arguments);
        }
        _ => visitor::walk_expr(&mut children, expr),
    }
    children.0
}

impl<'a> Visitor<'a> for Validator<'a, '_> {
    fn visit_body(&mut self, body: &'a [Stmt]) {
        for stmt in body {
            match stmt {
                Stmt::FunctionDef(def) if !analysis::unreachable(self.model, stmt.range()) => {
                    let top_level = ptr::eq(body, self.parsed.suite().as_slice());
                    self.function(stmt, def, top_level);
                }
                _ => self.visit_stmt(stmt),
            }
        }
    }

    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        if let Some(unsupported) = syntax::statement(stmt) {
            self.unsupported(self.head(stmt), &unsupported);
        }
        match stmt {
            // Only discard the result type in these two statement contexts.
            Stmt::Expr(s)
                if let Expr::Call(call) = s.value.as_ref()
                    && analysis::builtin(self.model, &call.func, "print") =>
            {
                self.check_syntax(&s.value);
                self.visit_call_arguments(call, true);
            }
            // A call that never returns has no result to represent.
            Stmt::Expr(s)
                if let Expr::Call(call) = s.value.as_ref()
                    && analysis::never(self.model, &s.value)
                    && self.own_function(&call.func) =>
            {
                self.visit_call_arguments(call, false);
            }
            Stmt::Expr(s) if syntax::inert(&s.value) => {}
            Stmt::For(s) => {
                self.check_rebound_reads(s);
                self.visit_iteration(&s.iter, &s.target);
                self.visit_body(&s.body);
                self.visit_body(&s.orelse);
            }
            // ty checks the declaration, which has no value to represent. In a
            // block or a function, it may not have run before a `def` reads
            // the name.
            _ if let Some(TypeName { name, .. }) =
                analysis::aliases::type_name(self.model, stmt) =>
            {
                if !self.parsed.suite().contains(stmt) {
                    let construct =
                        "type variable or alias declared in a block, a class or a function";
                    self.unsupported(name.range(), &Unsupported::new(construct, false));
                }
            }
            Stmt::Assign(s) => {
                self.visit_assigned(&s.targets, &s.value);
                for target in &s.targets {
                    self.visit_target(target, Some(&s.value));
                }
            }
            Stmt::AnnAssign(s) => {
                if let Some(value) = &s.value {
                    self.visit_assigned(slice::from_ref(&s.target), value);
                    self.callable_assignment(&s.annotation, value);
                }
                // ty declares a `Final` name with the type of its value or
                // of the qualifier's argument, which reads of it check.
                let qualified = matches!(s.target.as_ref(), Expr::Name(name)
                    if analysis::is_final(self.model, name));
                if !qualified {
                    self.visit_annotation(&s.annotation);
                    if self.type_error(&s.annotation).is_some() {
                        self.taint(&s.target);
                    }
                }
                // An annotation alone binds nothing.
                if s.value.is_some() || !s.target.is_name_expr() {
                    self.visit_target(&s.target, s.value.as_deref());
                }
            }
            // Names a rejected import binds have the types of a module the
            // program does not include.
            Stmt::Import(import) => {
                for alias in &import.names {
                    if self.import(Some(&alias.name), 0, alias.range()) {
                        let name = alias.asname.as_ref().unwrap_or(&alias.name);
                        self.tainted.insert(name.range());
                    }
                }
            }
            Stmt::ImportFrom(import) => self.visit_import_from(import),
            Stmt::ClassDef(class) => self.class_definition(class),
            Stmt::Raise(raise) => self.visit_raise(raise),
            Stmt::Assert(assert) => {
                self.visit_expr(&assert.test);
                if let Some(message) = &assert.msg
                    && !analysis::passes(self.model, assert)
                {
                    self.visit_expr(message);
                }
            }
            Stmt::Try(clauses) => self.visit_try(clauses),
            Stmt::With(statement) => self.visit_with(statement),
            Stmt::Delete(delete) => {
                for target in &delete.targets {
                    self.visit_deletion(target);
                }
            }
            Stmt::Return(StmtReturn {
                value: Some(value), ..
            }) => self.visit_returned(value),
            Stmt::Expr(s) => self.visit_expression_statement(&s.value),
            Stmt::AugAssign(assign) => {
                self.check_augmented(assign);
                visitor::walk_stmt(self, stmt);
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_keyword(&mut self, keyword: &'a Keyword) {
        self.unsupported(keyword.range(), &syntax::keyword_argument(keyword));
        visitor::walk_keyword(self, keyword);
    }

    // The decorator report covers its expression.
    fn visit_decorator(&mut self, _: &'a Decorator) {}

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(handler) = handler;
        if let Some(classes) = &handler.type_ {
            self.visit_caught_classes(classes, None);
        }
        self.clauses.push(Clause::Except);
        self.visit_body(&handler.body);
        self.clauses.pop();
    }

    fn visit_interpolated_string_element(&mut self, element: &'a InterpolatedStringElement) {
        // TODO(https://github.com/aaron-ang/ferropy/issues/192): ty releases after
        // 0.0.25 expose literal values
        // (https://github.com/astral-sh/ruff/pull/32316). After upgrading, reject
        // `:c` unless its argument is proven not to be a surrogate.
        visitor::walk_interpolated_string_element(self, element);
    }

    fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
        self.visit_iteration(&comprehension.iter, &comprehension.target);
        for condition in &comprehension.ifs {
            self.visit_expr(condition);
        }
    }

    // A `Callable` parameter's annotation has no type with a representation,
    // but each of its parts must have one.
    fn visit_parameters(&mut self, parameters: &'a Parameters) {
        for parameter in parameters.iter_non_variadic_params() {
            if let Some(default) = &parameter.default {
                self.visit_expr(default);
            }
        }
        for parameter in parameters {
            if !parameter.is_variadic() {
                self.visit_parameter(parameter.as_parameter());
            } else if let Some(annotation) = parameter.annotation() {
                // Only the type of the collected values matters: the
                // annotation can also be a starred tuple.
                let error = self.collection_error(parameter.as_parameter());
                if let Some((code, reason)) = error.filter(|_| self.typed) {
                    self.add(annotation, code, &reason);
                }
            }
        }
    }

    fn visit_parameter(&mut self, parameter: &'a Parameter) {
        let Some(annotation) = parameter.annotation.as_deref() else {
            return;
        };
        if self.parameters == ParameterKind::Exit
            && managers::opaque_annotation(self.model, annotation)
        {
            return;
        }
        let Some(callable) = analysis::callable_annotation(self.model, annotation) else {
            self.visit_annotation(annotation);
            return;
        };
        // Without parameter types, the function takes and returns tagged
        // values, and each call checks what it passes and receives.
        let Some(params) = callable.params else {
            return;
        };
        for part in params.iter().chain([callable.returns]) {
            self.visit_annotation(part);
        }
    }

    fn visit_match_case(&mut self, case: &'a MatchCase) {
        self.covering_pattern(case);
        visitor::walk_match_case(self, case);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        if let Pattern::MatchClass(pattern) = pattern {
            self.class_pattern(pattern);
        } else {
            visitor::walk_pattern(self, pattern);
        }
    }

    fn visit_annotation(&mut self, expr: &'a Expr) {
        // The annotation is a single type, including unions and generic
        // arguments, so its parts never carry an error of their own.
        if self.typed
            && let Some((code, reason)) = self.type_error(expr)
        {
            self.add(expr, code, &reason);
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        // The emitter replaces an operand that never runs with `unreachable!()`.
        if analysis::unreachable(self.model, expr.range()) || self.reads_alias(expr) {
            return;
        }
        // An unpacking target has no type of its own. Check each element instead.
        if let Expr::Tuple(ExprTuple { ctx, .. })
        | Expr::List(ExprList { ctx, .. })
        | Expr::Starred(ExprStarred { ctx, .. }) = expr
            && ctx.is_store()
        {
            self.check_syntax(expr);
            visitor::walk_expr(self, expr);
            return;
        }
        if self.typed
            && let Expr::Subscript(subscript) = expr
            && subscript.ctx.is_store()
            && subscript.value.inferred_type(self.model).is_none()
        {
            self.unsupported(
                expr.range(),
                &Unsupported::new(
                    "subscript assignment target without an inferred container type",
                    false,
                ),
            );
            self.untyped(|validator| visitor::walk_expr(validator, expr));
            return;
        }
        // The import of a stub is rejected, and so is every read through it.
        if let Expr::Attribute(attr) = expr
            && let Some(Type::ModuleLiteral(literal)) = attr.value.inferred_type(self.model)
            && program::stubbed(self.model, literal.module(self.model.db()))
            && !exports::module(self.program, self.model, &attr.value)
        {
            return;
        }
        if self.generator(expr) || self.module_attribute(expr) || self.own_attribute(expr) {
            return;
        }
        if self.named_function(expr) {
            return;
        }
        if let Expr::Lambda(lambda) = expr {
            self.visit_lambda(lambda);
            return;
        }
        // An unsupported construct is reported instead of its type.
        let reported = self.check_syntax(expr);
        if !reported {
            self.check_type(expr);
            self.check_operands(expr);
            self.check_hashable(expr);
            self.check_load_item(expr);
        }
        match expr {
            // One report covers a chain of attributes such as `os.path.sep`.
            Expr::Attribute(attr) if reported => {
                let mut base = attr.value.as_ref();
                while let Expr::Attribute(inner) = base {
                    base = &inner.value;
                }
                self.visit_expr(base);
            }
            // A slice object has no Rust type. Only its bounds are values.
            Expr::Subscript(sub) if let Expr::Slice(slice) = sub.slice.as_ref() => {
                self.visit_expr(&sub.value);
                for bound in [&slice.lower, &slice.upper, &slice.step]
                    .into_iter()
                    .flatten()
                {
                    self.visit_expr(bound);
                }
            }
            Expr::Named(named) => {
                self.visit_expr(&named.value);
                self.visit_target(&named.target, Some(&named.value));
            }
            Expr::Call(call)
                if analysis::builtin(self.model, &call.func, "isinstance")
                    && let [value, classes] = call.arguments.args.as_ref() =>
            {
                self.visit_isinstance(value, classes);
            }
            // The check of the whole reports the class.
            Expr::Subscript(_) if self.generic_class(expr).is_some() => {}
            Expr::Call(call) => {
                self.visit_callee(&call.func);
                self.check_receiver(call);
                let print = analysis::builtin(self.model, &call.func, "print");
                self.visit_call_arguments(call, print);
            }
            _ => visitor::walk_expr(self, expr),
        }
    }
}

#[derive(PartialEq)]
enum ParameterKind {
    Plain,
    // The parameters of an `__exit__` method.
    Exit,
}

// A clause of a `try` statement that can run while an exception is handled.
#[derive(PartialEq)]
enum Clause {
    Except,
    Finally,
}

// What a set does with a value.
#[derive(Clone, Copy)]
enum Member {
    // Stores it.
    Element,
    // Looks it up.
    Needle,
}

fn args(call: &ExprCall, role: Member) -> Vec<(&Expr, Member)> {
    call.arguments.args.iter().map(|arg| (arg, role)).collect()
}

// Report whether evaluating a default does nothing but read names.
fn inert_default(default: &Expr) -> bool {
    match default {
        Expr::UnaryOp(unary) => unary.operand.is_number_literal_expr(),
        Expr::Tuple(tuple) => tuple.iter().all(inert_default),
        default => default.is_name_expr() || default.is_literal_expr(),
    }
}
