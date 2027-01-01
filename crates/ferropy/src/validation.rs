//! Check syntax and types before emitting any statements.

mod aliases;
mod calls;
mod classes;
mod computed_modules;
mod coroutines;
mod dataclasses;
mod enums;
mod exceptions;
mod exits;
mod function_values;
mod functions;
mod generators;
mod growing;
mod hashing;
mod imports;
mod items;
mod iteration;
mod library;
mod module_getattr;
mod named;
mod operators;
mod patterns;
mod presence;
mod rebinding;
mod recursion;
mod stale;
mod suppressed;
mod targets;
mod type_checking;
mod types;
mod unpacking;

use std::{collections::HashSet, ptr, slice};

use ruff_db::{parsed::ParsedModuleRef, source};
use ruff_python_ast::{
    CmpOp, Comprehension, Decorator, ExceptHandler, Expr, ExprContext, ExprList, ExprStarred,
    ExprTuple, InterpolatedStringElement, Keyword, MatchCase, Operator, Parameter, Parameters,
    Pattern, Stmt, StmtAssert, StmtAugAssign, StmtFunctionDef, StmtReturn, StmtWith, UnaryOp,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextLen, TextRange};

use ty_python_semantic::{
    SemanticModel,
    types::{ProgramEnvironment, Type},
};

pub(crate) use self::exceptions::leaving_jumps;

use self::exceptions::Clause;
use self::functions::ParameterKind;
use self::imports::imported;
use self::library::check_library;
use crate::{
    analysis::{
        self,
        aliases::{InferredType, TypeName},
        classes::Classes,
        dynamic::{self, Uses},
        managers,
        rebinding::Rebound,
    },
    codegen::Crate,
    db::TranspilerDb,
    diagnostics::Report,
    marker,
    program::{self, Module, Program},
    rust_type::{self, ClassScope, RustType, UnsupportedType},
    syntax::{self, Unsupported},
};

/// Report the type aliases of a program that no later step can read, because
/// following one never ends, with misplaced native markers and the errors that ty
/// reports.
pub(crate) fn precheck(program: &Program) -> Result<(), Report> {
    let mut report = Report::default();
    if !growing::check(program, &mut report) {
        return Ok(());
    }
    for module in &program.modules {
        report.extend(Report::from_ty(&module.model));
    }
    marker::report_misplaced(program, &mut report);
    Err(report)
}

/// Check every module of a program and its import cycles, and collect the
/// findings in one report.
pub(crate) fn validate(
    program: &Program,
    db: &TranspilerDb,
    classes: &Classes,
    kind: Crate,
) -> Result<(), Report> {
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
    marker::report_misplaced(program, &mut report);
    suppressed::check(program, db, &mut report);
    stale::check(program, classes, &mut report);
    presence::check(program, classes, &mut report);
    program.check_cycles(&mut report);
    if kind.is_library() {
        check_library(program, &mut report);
    }
    report.check()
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
        unpacked: HashSet::new(),
        dynamic: dynamic::uses(program, classes, module),
    };
    validator.lazy_modules(parsed);
    validator.visit_body(parsed.suite());
    validator.unproven(None, parsed.suite());
    validator.check_rebound();
    named::check(model, parsed.suite(), &mut validator.report);
    recursion::check(model, parsed.suite(), &mut validator.report);
    type_checking::check(model, parsed, &mut validator.report);
    aliases::check(program, module, parsed.suite(), &mut validator.report);
    computed_modules::check(model, parsed, &mut validator.report);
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
    // The values that a statement drops or unpacks, so that a list and a tuple
    // of the same items are the same.
    unpacked: HashSet<TextRange>,
    // Where code can use a value of type `Any`.
    dynamic: Uses<'db>,
}

impl<'a, 'db> Validator<'a, 'db> {
    fn visit_augmented(&mut self, stmt: &'a Stmt, assign: &'a StmtAugAssign) {
        self.check_augmented(assign);
        let target = self.operand_type(&assign.target);
        if !matches!(
            (assign.op, target),
            (Operator::Add, Some(RustType::List)) | (Operator::BitOr, Some(RustType::Dict))
        ) {
            if !self.updates_with_any(assign) {
                self.check_union(&assign.target);
                self.check_union(&assign.value);
            }
            return visitor::walk_stmt(self, stmt);
        }
        // A list takes the items of any iterable on `+=`, as `extend` does, and
        // a dict takes the pairs of an iterable on `|=`, as `update` does.
        if assign.op == Operator::BitOr {
            self.check_entries(&assign.value);
        }
        self.visit_expr(&assign.target);
        self.holders.insert(assign.value.range());
        match assign.value.as_ref() {
            Expr::Generator(generator) => self.visit_consumed(&assign.value, generator),
            value if self.visit_iterable_source(value) => {}
            value => self.visit_expr(value),
        }
    }

    fn visit_assert(&mut self, assert: &'a StmtAssert) {
        self.visit_tested(&assert.test);
        if let Some(message) = &assert.msg
            && !analysis::passes(self.model, assert)
        {
            self.visit_expr(message);
        }
    }

    fn class_scope(&self) -> ClassScope<'a> {
        self.program.classes.scope(self.class)
    }

    fn rust_type(&self, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        self.represented(self.class_scope(), ty)
    }

    // The type that an annotation of a method has for an object of `class`,
    // which `Self` stands for.
    fn type_for(&self, class: usize, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        let scope = self.program.classes.scope(Some(class));
        self.represented(scope, ty)
    }

    // Only the places in `dynamic` take a value of type `Any`.
    fn represented(&self, scope: ClassScope, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        let db = self.model.db();
        if rust_type::contains_dynamic(db, ty) {
            return Err(UnsupportedType::Dynamic);
        }
        rust_type::to_rust_type(db, &self.environment, scope, ty)
    }

    fn visit_with(&mut self, statement: &'a StmtWith) {
        for item in &statement.items {
            // The emitter calls `__enter__` and `__exit__` of an object of
            // the program's classes, and of no other value.
            if self
                .operand_type(&item.context_expr)
                .is_some_and(|ty| ty.receivers().is_some())
            {
                self.visit_expr(&item.context_expr);
            } else {
                self.untyped(|validator| validator.visit_expr(&item.context_expr));
                let construct = "a `with` statement over a value that is not an object of the program's classes";
                self.unsupported(
                    item.context_expr.range(),
                    &Unsupported::new(construct, false),
                );
            }
            if let Some(target) = &item.optional_vars {
                self.untyped(|validator| validator.visit_expr(target));
                self.visit_stored(target, None);
            }
        }
        self.visit_body(&statement.body);
    }

    fn type_name(&self, name: &str) -> bool {
        let suite = self.parsed.suite().iter();
        suite
            .filter_map(|stmt| analysis::aliases::type_name(self.model, stmt))
            .any(|declared| declared.name.id == name)
    }

    fn range_attribute(&mut self, expr: &'a Expr) -> bool {
        if let Expr::Attribute(attr) = expr
            && matches!(attr.attr.as_str(), "start" | "stop" | "step")
            && attr
                .value
                .inferred_type(self.model)
                .is_some_and(|ty| self.rust_type(ty) == Ok(RustType::Range))
        {
            self.visit_expr(&attr.value);
            return true;
        }
        false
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

    // Check a statement that calls or awaits a function that never returns, and
    // report whether `value` does.
    fn visit_never(&mut self, value: &'a Expr) -> bool {
        if !analysis::never(self.model, value) {
            return false;
        }
        match value {
            Expr::Call(call)
                if self.own_function(&call.func)
                    || self
                        .program
                        .library_function(self.module, &call.func)
                        .is_some() =>
            {
                self.visit_call_arguments(call, false);
            }
            Expr::Await(awaited) => self.visit_awaited(value, awaited),
            _ => return false,
        }
        true
    }

    fn visit_expression_statement(&mut self, value: &'a Expr) {
        self.unpacked.insert(value.range());
        match value {
            Expr::Yield(item) => {
                if let Some(item) = &item.value {
                    self.visit_expr(item);
                }
            }
            Expr::YieldFrom(delegation) => self.visit_delegate(&delegation.value),
            _ => {
                // A generator that the program drops never starts.
                if let Expr::Call(call) = value {
                    if self.visit_driven(call) {
                        return;
                    }
                    self.holders.insert(value.range());
                }
                self.visit_expr(value);
            }
        }
    }

    // Report whether each identity comparison in `expr` that lacks `None` has
    // an object on a side.
    fn compares_object(&self, expr: &Expr) -> bool {
        let Expr::Compare(compare) = expr else {
            return false;
        };
        let operand = |operand: &Expr| {
            operand.inferred_type(self.model).is_some_and(|ty| {
                rust_type::holds_only_objects(
                    self.model.db(),
                    &self.environment,
                    self.class_scope(),
                    ty,
                )
            })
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

    // Report a subscript that an assignment stores to if ty knows no type for
    // its container.
    fn untyped_target(&mut self, expr: &'a Expr) -> bool {
        let untyped = self.typed
            && matches!(expr, Expr::Subscript(subscript) if subscript.ctx.is_store()
                && subscript.value.inferred_type(self.model).is_none());
        if untyped {
            self.unsupported(
                expr.range(),
                &Unsupported::new(
                    "subscript assignment target without an inferred container type",
                    false,
                ),
            );
            self.untyped(|validator| visitor::walk_expr(validator, expr));
        }
        untyped
    }

    // Check code whose names have no usable types, such as a lambda body,
    // for syntax only.
    fn untyped(&mut self, visit: impl FnOnce(&mut Self)) {
        let typed = self.typed;
        self.typed = false;
        visit(self);
        self.typed = typed;
    }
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
            Stmt::Expr(s) if self.visit_never(&s.value) => {}
            Stmt::Expr(s) if syntax::inert(&s.value) => {}
            Stmt::For(s) => {
                self.check_rebound_reads(s);
                self.unpacked.insert(s.iter.range());
                if s.is_async {
                    self.visit_async_iteration(&s.iter, &s.target);
                } else {
                    self.visit_iteration(&s.iter, &s.target);
                }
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
                if matches!(&*s.targets, [Expr::Tuple(_) | Expr::List(_)]) {
                    self.unpacked.insert(s.value.range());
                }
                self.visit_assigned(&s.targets, &s.value);
                for target in &s.targets {
                    self.visit_target(target, Some(&s.value));
                }
            }
            Stmt::AnnAssign(s) => {
                if self.stop_value(s) {
                    // The annotation gives the value its type.
                } else if let Some(value) = &s.value {
                    self.visit_assigned(slice::from_ref(&s.target), value);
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
                    let rejected = self.import(Some(&alias.name), 0, alias.range());
                    if rejected {
                        let name = alias.asname.as_ref().unwrap_or(&alias.name);
                        self.tainted.insert(name.range());
                    }
                }
            }
            Stmt::ImportFrom(import) => self.visit_import_from(import),
            Stmt::ClassDef(class) => self.class_definition(class),
            Stmt::Raise(raise) => self.visit_raise(raise),
            Stmt::Assert(assert) => self.visit_assert(assert),
            Stmt::If(s) => self.visit_if(s),
            Stmt::While(s) => {
                self.visit_tested(&s.test);
                self.visit_body(&s.body);
                self.visit_body(&s.orelse);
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
            Stmt::AugAssign(assign) => self.visit_augmented(stmt, assign),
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
        if comprehension.is_async {
            self.visit_async_iteration(&comprehension.iter, &comprehension.target);
        } else {
            self.visit_iteration(&comprehension.iter, &comprehension.target);
        }
        for condition in &comprehension.ifs {
            self.visit_tested(condition);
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
        self.visit_pattern(&case.pattern);
        if let Some(guard) = &case.guard {
            self.visit_tested(guard);
        }
        self.visit_body(&case.body);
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
        if analysis::unreachable(self.model, expr.range())
            || self.missing_exception(expr)
            || self.reads_alias(expr)
        {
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
        if self.untyped_target(expr) {
            return;
        }
        // The import of a stub is rejected, and so is every read through it.
        if let Expr::Attribute(attr) = expr
            && let Some(Type::ModuleLiteral(literal)) = attr.value.inferred_type(self.model)
            && program::stubbed(self.model, literal.module(self.model.db()))
            && !marker::module(self.program, self.model, &attr.value)
        {
            return;
        }
        if self.generator(expr)
            || self.module_attribute(expr)
            || self.own_attribute(expr)
            || self.slice_attribute(expr)
            || self.range_attribute(expr)
        {
            return;
        }
        if self.named_function(expr) || self.builtin_method(expr) {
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
            // Only the bounds of a slice expression need value checks; the slice
            // itself is a `slice` object.
            Expr::Subscript(sub) if let Expr::Slice(slice) = sub.slice.as_ref() => {
                self.visit_expr(&sub.value);
                let bounds = [&slice.lower, &slice.upper, &slice.step];
                for bound in bounds.into_iter().flatten() {
                    self.visit_expr(bound);
                }
            }
            Expr::Named(named) => {
                self.visit_expr(&named.value);
                self.visit_target(&named.target, Some(&named.value));
            }
            Expr::Call(call)
                if let Some(test) = ["isinstance", "issubclass"]
                    .into_iter()
                    .find(|name| analysis::builtin(self.model, &call.func, name))
                    && let [value, classes] = call.arguments.args.as_ref() =>
            {
                self.visit_class_test(test, value, classes);
            }
            // The check of the whole reports the class.
            Expr::Subscript(_) if self.generic_class(expr).is_some() => {}
            Expr::Call(call) => {
                self.check_operation(call);
                self.visit_callee(&call.func);
                self.check_receiver(call);
                let print = analysis::builtin(self.model, &call.func, "print");
                self.visit_call_arguments(call, print);
            }
            Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                self.visit_measured(&unary.operand);
            }
            Expr::If(choice) => self.visit_choice(choice),
            Expr::Starred(starred) => {
                self.check_iterated(&starred.value);
                self.visit_expr(&starred.value);
            }
            Expr::Compare(compare) if let [CmpOp::In | CmpOp::NotIn] = compare.ops.as_ref() => {
                self.visit_expr(&compare.operands[0]);
                self.visit_haystack(&compare.operands[1]);
            }
            Expr::YieldFrom(delegation) => self.visit_delegate(&delegation.value),
            Expr::Await(awaited) => self.visit_awaited(expr, awaited),
            _ => visitor::walk_expr(self, expr),
        }
    }
}

impl<'a> Validator<'a, '_> {
    fn slice_attribute(&mut self, expr: &'a Expr) -> bool {
        let Expr::Attribute(attr) = expr else {
            return false;
        };
        if !attr.ctx.is_load()
            || !matches!(attr.attr.as_str(), "start" | "stop" | "step")
            || self.operand_type(&attr.value) != Some(RustType::Slice)
        {
            return false;
        }
        self.check_type(expr);
        self.visit_expr(&attr.value);
        true
    }
}
