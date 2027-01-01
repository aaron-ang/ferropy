//! Shared Python loading, name resolution, control flow and ownership.

pub(crate) mod aliases;
pub(crate) mod asynchronous;
pub(crate) mod class_patterns;
pub(crate) mod classes;
pub(crate) mod closure;
pub(crate) mod dataclasses;
pub(crate) mod dead;
pub(crate) mod decorators;
pub(crate) mod deletions;
pub(crate) mod dynamic;
pub(crate) mod enums;
pub(crate) mod exceptions;
pub(crate) mod flow;
pub(crate) mod iterables;
pub(crate) mod literals;
pub(crate) mod managers;
pub(crate) mod named;
pub(crate) mod narrowing;
pub(crate) mod operators;
pub(crate) use ferropy_hir::ownership;
pub(crate) mod rebinding;
pub(crate) mod unwinding;

use std::collections::HashSet;

use anyhow::{Context, Result, anyhow};
use ruff_db::files::{self, File};
use ruff_db::parsed::ParsedModuleRef;
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_python_ast::name::UnqualifiedName;
use ruff_python_ast::{
    Alias, Comprehension, Expr, ExprAttribute, ExprName, ExprRef, Identifier, Parameters, Pattern,
    PythonVersion, Stmt, StmtAssert, StmtClassDef, StmtFunctionDef, helpers,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{
    definition::{Definition, DefinitionKind},
    place::ScopedPlaceId,
    scope::NodeWithScopeRef,
    semantic_index,
    symbol::Symbol,
};
use ty_python_semantic::TypeQualifiers;
use ty_python_semantic::types::{SpecialFormType, Type, ide_support, list_members};

use crate::db::TranspilerDb;
use crate::hir::{builtins::Builtin, ops::HirPythonVersion};
use crate::python_version;
use crate::rust_type;

use self::aliases::InferredType;
pub(crate) use self::aliases::Model;

/// How the loaded file will be used.
#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    /// Report types for any Python release ty accepts.
    Inspect,
    /// Generate a program, which needs a release the runtime reproduces.
    Emit,
}

pub(crate) fn open(
    path: &SystemPath,
    requested: Option<PythonVersion>,
    purpose: Purpose,
) -> Result<(TranspilerDb, File)> {
    let path = absolute(path)?;
    let root = path
        .parent()
        .context("Python file must have a parent directory")?
        .to_path_buf();
    open_in(&path, &root, requested, purpose)
}

/// Open the absolute file `path` with `root` as the source root, the
/// directory whose modules ty resolves the file's imports against.
pub(crate) fn open_in(
    path: &SystemPath,
    root: &SystemPath,
    requested: Option<PythonVersion>,
    purpose: Purpose,
) -> Result<(TranspilerDb, File)> {
    let target = python_version::resolve(path, requested)?;
    let python = match purpose {
        Purpose::Inspect => target.python,
        Purpose::Emit => target.supported()?,
    };
    let db = TranspilerDb::new(root.to_path_buf(), python)?;
    let file =
        files::system_path_to_file(&db, path).with_context(|| format!("Cannot open {path}"))?;
    Ok((db, file))
}

/// Return `path` made absolute, with symbolic links resolved.
pub(crate) fn absolute(path: &SystemPath) -> Result<SystemPathBuf> {
    let absolute = dunce::canonicalize(path).with_context(|| format!("Cannot open {path}"))?;
    SystemPathBuf::from_path_buf(absolute)
        .map_err(|path| anyhow!("Path is not valid UTF-8: {}", path.display()))
}

pub(crate) fn builtin(model: &Model, expr: &Expr, expected: &str) -> bool {
    let Expr::Name(name) = expr else {
        return false;
    };
    name.id == expected && unbound(model, name)
}

/// Return the known [`Builtin`] that `expr` names when it is unbound in
/// `model`, or `None` otherwise.
pub(crate) fn named_builtin(model: &Model, expr: &Expr) -> Option<Builtin> {
    let Expr::Name(name) = expr else {
        return None;
    };
    unbound(model, name)
        .then(|| name.id.as_str().parse().ok())
        .flatten()
}

/// Report whether `expr` is `object.__setattr__`, which sets an attribute of
/// an object whatever `__setattr__` its class has.
pub(crate) fn object_setattr(model: &Model, expr: &Expr) -> bool {
    matches!(expr, Expr::Attribute(attr)
        if &attr.attr == "__setattr__" && builtin(model, &attr.value, "object"))
}

/// When Python evaluates the annotations of a module's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Annotations {
    /// When it runs the code around them.
    Evaluated,
    /// When something reads them.
    Deferred,
    /// Never: they are strings.
    Postponed,
}

/// When Python `version` evaluates the annotations in the module `suite`.
pub(crate) fn annotations(suite: &[Stmt], version: impl Into<HirPythonVersion>) -> Annotations {
    let postponed = suite.iter().any(|stmt| {
        matches!(stmt, Stmt::ImportFrom(import)
            if import.module.as_deref() == Some("__future__")
                && import.names.iter().any(|alias| alias.name.as_str() == "annotations"))
    });
    if postponed {
        Annotations::Postponed
    } else if version.into() < HirPythonVersion::PY314 {
        Annotations::Evaluated
    } else {
        Annotations::Deferred
    }
}

/// Report whether `expr` names one of the functions that the standard `typing`
/// or `typing_extensions` module defines under one of `names`.
pub(crate) fn typing_function(model: &Model, expr: &Expr, names: &[&str]) -> bool {
    standard_function(model, expr, &["typing", "typing_extensions"], names)
}

/// Report whether `expr` names one of the functions that one of the standard
/// `modules` defines under one of `names`. ty resolves the name, so an import
/// under another name counts too. Any other expression can run code before it
/// returns the function, so it does not count.
pub(crate) fn standard_function(
    model: &Model,
    expr: &Expr,
    modules: &[&str],
    names: &[&str],
) -> bool {
    UnqualifiedName::from_expr(expr).is_some()
        && expr.inferred_type(model).is_some_and(|ty| {
            matches!(ty, Type::FunctionLiteral(_)) && standard_definition(model, ty, modules, names)
        })
}

/// Report whether `ty` is a function or a class that one of the standard
/// `modules` defines under one of `names`, or an instance of such a class.
pub(crate) fn standard_definition(
    model: &Model,
    ty: Type,
    modules: &[&str],
    names: &[&str],
) -> bool {
    let db = model.db();
    let Some(definition) = ty
        .definition(db, &model.program_environment())
        .and_then(|found| found.definition())
    else {
        return false;
    };
    let module =
        ty_module_resolver::file_to_module(db, definition.program_file(db).resolver_file(db));
    definition.file(db).is_stub(db)
        && module.is_some_and(|module| modules.contains(&module.name(db).as_str()))
        && definition
            .name(db)
            .is_some_and(|name| names.contains(&name.as_str()))
}

/// Report whether `expr` calls the builtin `super`.
pub(crate) fn is_super(model: &Model, expr: &Expr) -> bool {
    matches!(expr, Expr::Call(call) if builtin(model, &call.func, "super"))
}

// Report whether no binding in the program supplies `name`, so it names a
// builtin or a module attribute that Python sets, such as `__name__`.
fn unbound(model: &Model, name: &ExprName) -> bool {
    model
        .reaching_definitions(name)
        .is_some_and(|defs| defs.definitions().is_empty() && !defs.identifies_all_bindings())
}

// Report whether `name` reads a module attribute that Python sets before
// the module's code runs, such as `__name__`.
pub(crate) fn implicit(model: &Model, name: &ExprName) -> bool {
    helpers::is_dunder(&name.id) && unbound(model, name)
}

const CLASSES: [(&str, &str); 13] = [
    ("bool", "Bool"),
    ("int", "Int"),
    ("float", "Float"),
    ("complex", "Complex"),
    ("str", "Str"),
    ("bytes", "Bytes"),
    ("list", "List"),
    ("dict", "Dict"),
    ("tuple", "Tuple"),
    ("set", "Set"),
    ("frozenset", "FrozenSet"),
    ("slice", "Slice"),
    ("range", "Range"),
];

pub(crate) fn builtin_class(model: &Model, expr: &Expr) -> Option<&'static str> {
    CLASSES
        .iter()
        .find(|(python, _)| builtin(model, expr, python))
        .map(|(_, class)| *class)
}

/// Report whether `expr` names a built-in class that the runtime can hold.
pub(crate) fn names_builtin_class(model: &Model, expr: &Expr) -> bool {
    builtin_class(model, expr).is_some()
        || builtin(model, expr, "object")
        || builtin(model, expr, "type")
        || exceptions::builtin_line(model, expr).is_some()
}

// Report whether ty declares `name` with the `Final` qualifier, which it
// enforces by rejecting every other binding of the name.
pub(crate) fn is_final(model: &Model, name: &ExprName) -> bool {
    model
        .type_qualifiers(ExprRef::Name(name))
        .contains(TypeQualifiers::FINAL)
}

/// The type of the values that `attribute` can hold, before any narrowing.
pub(crate) fn attribute_type<'db>(
    model: &Model<'db>,
    attribute: &ExprAttribute,
) -> Option<Type<'db>> {
    let ty = model.static_member_type_for_attribute(attribute)?;
    if !matches!(ty, Type::SlotDescriptor(_)) {
        return Some(aliases::expand(model.db(), ty));
    }
    let object = attribute.value.inferred_type(model)?;
    list_members::all_members(model.db(), &model.program_environment(), object)
        .into_iter()
        .find(|member| member.name == attribute.attr.id)
        .map(|member| aliases::expand(model.db(), member.ty))
}

/// The types that a read of `attribute` has before any narrowing, one for each
/// member of the union that the object's type is.
pub(crate) fn attribute_types<'db>(
    model: &Model<'db>,
    attribute: &ExprAttribute,
) -> Vec<Type<'db>> {
    let read = attribute.inferred_type(model);
    if read.is_some() && model.static_member_type_for_attribute(attribute) == read {
        return Vec::from_iter(read);
    }
    let (db, environment) = (model.db(), model.program_environment());
    let object = attribute.value.inferred_type(model);
    object
        .into_iter()
        .flat_map(|object| rust_type::elements(db, object))
        .flat_map(|object| list_members::all_members(db, &environment, object))
        .filter(|member| member.name == attribute.attr.id)
        .map(|member| member.ty)
        .collect()
}

// Report whether ty types `expr` as `Never`, as it does a `NoReturn`
// annotation and a call of a function with that annotation.
pub(crate) fn never(model: &Model, expr: &Expr) -> bool {
    matches!(expr.inferred_type(model), Some(Type::Never))
}

// ty proves this code never runs for the checked release, for example after
// `return` or in a branch that narrowing rules out, and types it as `Never`.
// Native code skips it: the strict gate rejects reads of `TYPE_CHECKING` whose
// value matters, and native functions enforce their annotations. CPython may
// still run it, so what the interpreter does depends on [`dead::Dead`] instead.
pub(crate) fn unreachable(model: &Model, range: TextRange) -> bool {
    ide_support::unreachable_ranges(model.db(), model.program_file())
        .iter()
        .any(|unreachable| unreachable.range.contains_range(range))
}

/// Report whether ty proves that an assertion passes: that its test is
/// `True`, or that no value of a variable its message reads fails it.
pub(crate) fn passes(model: &Model, assert: &StmtAssert) -> bool {
    // Finds the names an expression always reads. ty can also rule out the
    // operands that it may skip.
    struct Reads<'m, 'db> {
        model: &'m Model<'db>,
        never: bool,
    }
    impl<'e> Visitor<'e> for Reads<'_, '_> {
        fn visit_expr(&mut self, expr: &'e Expr) {
            match expr {
                Expr::Name(_) => self.never |= never(self.model, expr),
                Expr::If(conditional) => self.visit_expr(&conditional.test),
                Expr::BoolOp(boolean) => self.visit_expr(&boolean.values[0]),
                Expr::Compare(compare) => {
                    for operand in &compare.operands[..2] {
                        self.visit_expr(operand);
                    }
                }
                Expr::ListComp(_)
                | Expr::SetComp(_)
                | Expr::DictComp(_)
                | Expr::Generator(_)
                | Expr::Lambda(_) => {}
                _ => visitor::walk_expr(self, expr),
            }
        }
    }
    let mut reads = Reads {
        model,
        never: assert.test.inferred_type(model) == Some(Type::bool_literal(true)),
    };
    if let Some(message) = &assert.msg {
        reads.visit_expr(message);
    }
    reads.never
}

/// Report whether ty proves that some code within `range` never runs.
pub(crate) fn prunes(model: &Model, range: TextRange) -> bool {
    ide_support::unreachable_ranges(model.db(), model.program_file())
        .iter()
        .any(|unreachable| range.contains_range(unreachable.range))
}

// Skip statements that ty proves never run, which it types as `Never`.
pub(crate) fn reachable<'s>(model: &Model, body: &'s [Stmt]) -> Vec<&'s Stmt> {
    body.iter()
        .filter(|stmt| !unreachable(model, stmt.range()))
        .collect()
}

/// The functions that the reachable def statements in `body` define in its
/// scope, in source order, including those in blocks such as an `if`.
pub(crate) fn scope_functions<'s>(model: &Model, body: &'s [Stmt]) -> Vec<&'s StmtFunctionDef> {
    struct Defs<'m, 'db, 's> {
        model: &'m Model<'db>,
        found: Vec<&'s StmtFunctionDef>,
    }
    impl<'s> Visitor<'s> for Defs<'_, '_, 's> {
        fn visit_stmt(&mut self, stmt: &'s Stmt) {
            if unreachable(self.model, stmt.range()) {
                return;
            }
            match stmt {
                Stmt::FunctionDef(def) => {
                    if !decorators::overload(self.model, def) {
                        self.found.push(def);
                    }
                }
                Stmt::ClassDef(_) => {}
                _ => visitor::walk_stmt(self, stmt),
            }
        }

        fn visit_expr(&mut self, _: &'s Expr) {}
    }
    let mut defs = Defs {
        model,
        found: Vec::new(),
    };
    defs.visit_body(body);
    defs.found
}

/// The definitions of `name` that bind the module's own variable: those in its
/// scope and those in a scope that declares the name `global`.
pub(crate) fn global_definitions<'db>(model: &Model<'db>, name: &str) -> Vec<Definition<'db>> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let mut definitions = definitions_named(model, name);
    definitions.retain(|definition| {
        let scope = definition.file_scope(db);
        let table = index.place_table(scope);
        let symbol = table.symbol_id(name).map(|symbol| table.symbol(symbol));
        scope.is_global() || symbol.is_some_and(Symbol::is_global)
    });
    definitions
}

/// Report whether `function` assigns its parameter `name`.
pub(crate) fn reassigns(model: &Model, function: &StmtFunctionDef, name: &str) -> bool {
    let index = semantic_index(model.db(), model.program_file());
    let scope = index.node_scope(NodeWithScopeRef::Function(function));
    index
        .place_table(scope)
        .symbol_by_name(name)
        .is_some_and(Symbol::is_reassigned)
}

/// Report whether `function` binds or annotates `name`, or declares it to be
/// another scope's variable.
pub(crate) fn declares(model: &Model, function: &StmtFunctionDef, name: &str) -> bool {
    let index = semantic_index(model.db(), model.program_file());
    let scope = index.node_scope(NodeWithScopeRef::Function(function));
    index
        .place_table(scope)
        .symbol_by_name(name)
        .is_some_and(|symbol| symbol.is_local() || symbol.has_scope_declaration())
}

/// The targets of the assignment expressions that bind variables of the body
/// of `class`.
pub(crate) fn named_in_body(
    model: &Model,
    parsed: &ParsedModuleRef,
    class: &StmtClassDef,
) -> Vec<TextRange> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let body = index.node_scope(NodeWithScopeRef::Class(class));
    index
        .use_def_map(db, body)
        .definitions_with_usage()
        .map(|(_, definition, _)| definition.kind(db))
        .filter(|kind| matches!(kind, DefinitionKind::NamedExpression(_)))
        .map(|kind| kind.target_range(parsed))
        .collect()
}

/// The names that the functions in `class` bind or read, as the source spells
/// them.
pub(crate) fn function_names(model: &Model, class: &StmtClassDef) -> HashSet<String> {
    let index = semantic_index(model.db(), model.program_file());
    let body = index.node_scope(NodeWithScopeRef::Class(class));
    let mut found = HashSet::new();
    let mut pending = vec![body];
    while let Some(parent) = pending.pop() {
        for (scope, _) in index.child_scopes(parent) {
            let names = index.place_table(scope).symbols();
            found.extend(names.map(|symbol| symbol.name().to_string()));
            pending.push(scope);
        }
    }
    found
}

/// The definitions of `name` in every scope of the module, including those in
/// code that ty proves unreachable.
pub(crate) fn definitions_named<'db>(model: &Model<'db>, name: &str) -> Vec<Definition<'db>> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let mut found = Vec::new();
    for scope in index.scope_ids() {
        let scope = scope.file_scope_id(db);
        let Some(symbol) = index.place_table(scope).symbol_id(name) else {
            continue;
        };
        found.extend(
            index
                .use_def_map(db, scope)
                .definitions_with_usage()
                .map(|(_, definition, _)| definition)
                .filter(|definition| {
                    definition.place(db) == ScopedPlaceId::Symbol(symbol)
                        && definition.kind(db).is_user_visible()
                }),
        );
    }
    found
}

/// Report whether every binding that reaches `name` is a `def` statement.
pub(crate) fn names_function(model: &Model, name: &ExprName) -> bool {
    let db: &dyn ty_python_core::Db = model.db();
    model.reaching_definitions(name).is_some_and(|reaching| {
        let definitions = reaching.definitions();
        !definitions.is_empty()
            && definitions
                .iter()
                .all(|definition| definition.kind(db).is_function_def())
    })
}

/// Report whether every binding that reaches `name` is the parameter whose name
/// stands at `parameter`.
pub(crate) fn names_parameter(
    model: &Model,
    parsed: &ParsedModuleRef,
    name: &ExprName,
    parameter: TextRange,
) -> bool {
    let db: &dyn ty_python_core::Db = model.db();
    model.reaching_definitions(name).is_some_and(|reaching| {
        let definitions = reaching.definitions();
        !definitions.is_empty()
            && definitions.iter().all(|definition| {
                let kind = definition.kind(db);
                definition.file(db) == model.file()
                    && matches!(kind, DefinitionKind::Parameter(_))
                    && kind.target_range(parsed) == parameter
            })
    })
}

/// Report whether `name` can read the parameter that `parameter` names, or also
/// another binding. The bindings that a loop repeats can include it.
pub(crate) fn can_read_parameter(
    model: &Model,
    parsed: &ParsedModuleRef,
    name: &ExprName,
    parameter: &Identifier,
) -> bool {
    let db: &dyn ty_python_core::Db = model.db();
    name.id == parameter.id
        && model.reaching_definitions(name).is_none_or(|reaching| {
            reaching.definitions().iter().any(|definition| {
                let kind = definition.kind(db);
                definition.file(db) == model.file()
                    && match kind {
                        DefinitionKind::Parameter(_) => {
                            kind.target_range(parsed) == parameter.range
                        }
                        DefinitionKind::LoopHeader(_) => true,
                        _ => false,
                    }
            })
        })
}

pub(crate) fn module_level(model: &Model, name: &ExprName) -> bool {
    let db: &dyn ty_python_core::Db = model.db();
    model.reaching_definitions(name).is_some_and(|reaching| {
        let definitions = reaching.definitions();
        !definitions.is_empty()
            && definitions
                .iter()
                .all(|definition| definition.file_scope(db).is_global())
    })
}

/// Collect the names that `stmt` assigns, defines or imports in its scope.
pub(crate) fn stored_names(stmt: &Stmt) -> Vec<&str> {
    struct Stores<'e>(Vec<&'e str>);
    impl<'e> Visitor<'e> for Stores<'e> {
        fn visit_expr(&mut self, expr: &'e Expr) {
            match expr {
                Expr::Name(name) if name.ctx.is_store() => self.0.push(name.id.as_str()),
                // A comprehension's targets bind its own scope, unlike the
                // assignment expressions in it.
                Expr::ListComp(_) | Expr::SetComp(_) | Expr::DictComp(_) | Expr::Generator(_) => {
                    let targets = named::targets(expr);
                    self.0
                        .extend(targets.into_iter().map(|name| name.id.as_str()));
                }
                Expr::Lambda(_) => {}
                _ => visitor::walk_expr(self, expr),
            }
        }

        fn visit_alias(&mut self, alias: &'e Alias) {
            let name = alias.asname.as_ref().unwrap_or(&alias.name);
            self.0.push(name.split('.').next().unwrap_or_default());
        }

        fn visit_pattern(&mut self, pattern: &'e Pattern) {
            self.0
                .extend(pattern.capture_name().map(Identifier::as_str));
            visitor::walk_pattern(self, pattern);
        }

        // A def or class binds its name, and its body binds its own scope.
        fn visit_stmt(&mut self, stmt: &'e Stmt) {
            match stmt {
                Stmt::FunctionDef(def) => self.0.push(def.name.as_str()),
                Stmt::ClassDef(class) => self.0.push(class.name.as_str()),
                _ => visitor::walk_stmt(self, stmt),
            }
        }
    }

    let mut stores = Stores(Vec::new());
    stores.visit_stmt(stmt);
    stores.0
}

/// The parts of a `Callable[[...], R]` annotation: the parameter types, or
/// `None` for `Callable[..., R]`, and the return type.
pub(crate) struct CallableAnnotation<'a> {
    pub(crate) params: Option<&'a [Expr]>,
    pub(crate) returns: &'a Expr,
}

/// Split an annotation that subscripts `typing.Callable` or
/// `collections.abc.Callable`, or return `None` for any other annotation.
pub(crate) fn callable_annotation<'a>(
    model: &Model,
    annotation: &'a Expr,
) -> Option<CallableAnnotation<'a>> {
    let Expr::Subscript(subscript) = annotation else {
        return None;
    };
    if !matches!(
        subscript.value.inferred_type(model),
        Some(Type::SpecialForm(
            SpecialFormType::TypingCallable | SpecialFormType::CollectionsAbcCallable
        ))
    ) {
        return None;
    }
    let Expr::Tuple(tuple) = subscript.slice.as_ref() else {
        return None;
    };
    let [params, returns] = tuple.elts.as_slice() else {
        return None;
    };
    let params = match params {
        Expr::List(list) => Some(list.elts.as_slice()),
        _ => None,
    };
    Some(CallableAnnotation { params, returns })
}

/// Report whether `def` yields, so that a call of it makes a generator.
pub(crate) fn yields(def: &StmtFunctionDef) -> bool {
    let mut found = Suspensions::default();
    found.visit_body(&def.body);
    found.yields
}

/// Report whether other code can run while `def` is suspended, at a `yield` or
/// an `await`.
pub(crate) fn suspends(def: &StmtFunctionDef) -> bool {
    let mut found = Suspensions::default();
    found.visit_body(&def.body);
    found.yields || found.awaits
}

/// Report whether the body of `def` can go on after the `GeneratorExit` that
/// closes it, which takes a `try` or a `with` statement.
pub(crate) fn resists_exit(def: &StmtFunctionDef) -> bool {
    struct Clauses(bool);
    impl<'a> Visitor<'a> for Clauses {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::Try(_) | Stmt::With(_) => self.0 = true,
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                _ => visitor::walk_stmt(self, stmt),
            }
        }
    }
    let mut clauses = Clauses(false);
    clauses.visit_body(&def.body);
    clauses.0
}

/// Report whether dropping a generator or a coroutine can run code of a program
/// made of `suites`, which takes a `try` or a `with` statement in one.
pub(crate) fn drops_suspended<'a>(suites: impl IntoIterator<Item = &'a [Stmt]>) -> bool {
    struct Functions(bool);
    impl<'a> Visitor<'a> for Functions {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if let Stmt::FunctionDef(def) = stmt {
                self.0 |= suspends(def) && resists_exit(def);
            }
            visitor::walk_stmt(self, stmt);
        }
    }
    let mut functions = Functions(false);
    for suite in suites {
        functions.visit_body(suite);
    }
    functions.0
}

// Finds the `yield` and `await` expressions of a function, not of those nested
// in it.
#[derive(Default)]
struct Suspensions {
    yields: bool,
    awaits: bool,
}

impl<'a> Visitor<'a> for Suspensions {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            // The function evaluates the decorators, the defaults and the
            // bases, but not the body.
            Stmt::FunctionDef(def) => {
                for decorator in &def.decorator_list {
                    self.visit_decorator(decorator);
                }
                self.visit_defaults(&def.parameters);
            }
            Stmt::ClassDef(class) => {
                for decorator in &class.decorator_list {
                    self.visit_decorator(decorator);
                }
                if let Some(arguments) = &class.arguments {
                    self.visit_arguments(arguments);
                }
            }
            _ => {
                self.awaits |= matches!(stmt, Stmt::With(with) if with.is_async)
                    || matches!(stmt, Stmt::For(repeat) if repeat.is_async);
                visitor::walk_stmt(self, stmt);
            }
        }
    }
    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Yield(_) | Expr::YieldFrom(_) => self.yields = true,
            Expr::Await(awaited) => {
                self.awaits = true;
                self.visit_expr(&awaited.value);
            }
            Expr::Lambda(lambda) => {
                if let Some(parameters) = &lambda.parameters {
                    self.visit_defaults(parameters);
                }
            }
            Expr::Generator(generator) => self.visit_expr(&generator.generators[0].iter),
            _ => visitor::walk_expr(self, expr),
        }
    }
    fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
        self.awaits |= comprehension.is_async;
        visitor::walk_comprehension(self, comprehension);
    }
}

impl Suspensions {
    fn visit_defaults(&mut self, parameters: &Parameters) {
        let parameters = parameters.iter_non_variadic_params();
        for default in parameters.filter_map(|parameter| parameter.default.as_deref()) {
            self.visit_expr(default);
        }
    }
}

/// Report whether a comprehension that builds `elements` awaits, outside its
/// first iterable, which the enclosing scope evaluates.
pub(crate) fn awaits_in(generators: &[Comprehension], elements: &[&Expr]) -> bool {
    let mut found = Suspensions::default();
    for (index, clause) in generators.iter().enumerate() {
        found.awaits |= clause.is_async;
        let iterable = (index > 0).then_some(&clause.iter);
        for part in clause.ifs.iter().chain(iterable) {
            found.visit_expr(part);
        }
    }
    for element in elements {
        found.visit_expr(element);
    }
    found.awaits
}

/// Report whether `expr` yields, outside the lambdas in it.
pub(crate) fn yields_in(expr: &Expr) -> bool {
    let mut found = Suspensions::default();
    found.visit_expr(expr);
    found.yields
}

/// Report whether `def` has a `return` with a value other than a literal
/// `None`.
pub(crate) fn returns_value(def: &StmtFunctionDef) -> bool {
    struct Returns(bool);
    impl<'a> Visitor<'a> for Returns {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::Return(ret) => {
                    let value = ret.value.as_deref();
                    self.0 |= value.is_some_and(|value| !value.is_none_literal_expr());
                }
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                _ => visitor::walk_stmt(self, stmt),
            }
        }
    }
    let mut returns = Returns(false);
    returns.visit_body(&def.body);
    returns.0
}
