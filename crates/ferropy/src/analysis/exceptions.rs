//! Recognize built-in exceptions and what the program's classes inherit from
//! them.

use std::{
    collections::{HashMap, HashSet},
    iter, slice,
};

use ruff_db::parsed;
use ruff_python_ast::{
    Expr, Keyword, Stmt, StmtClassDef,
    visitor::{self, Visitor},
};
use ruff_python_stdlib::builtins;
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{
    SemanticModel,
    types::{KnownClass, Type, UnionType},
};

use crate::{
    analysis::{self, aliases::InferredType, classes, dunder::Dunder},
    library,
    syntax::Unsupported,
};

/// A built-in exception, as its class declares it.
pub(crate) struct Builtin {
    /// The class it derives from, which is the first of its bases. The stubs
    /// give `ExceptionGroup` a second one, `Exception`, that this chain leaves
    /// out. Nothing needs it: `except` clauses and `split` test the runtime's
    /// own class, which derives from `Exception`.
    pub(crate) base: Option<&'static str>,
    members: HashSet<String>,
}

impl Builtin {
    /// Report whether the class itself defines the attribute `name`.
    pub(crate) fn defines(&self, name: &str) -> bool {
        self.members.contains(name)
    }
}

// Report whether the built-in exception `class` has an `__init__` of its own,
// which the stubs mostly leave out. Before 3.14, every class had one, so that a
// base class after it could not run its own.
fn initializes(class: &str) -> bool {
    matches!(
        class,
        "BaseException"
            | "BaseExceptionGroup"
            | "StopIteration"
            | "SystemExit"
            | "ImportError"
            | "OSError"
            | "SyntaxError"
            | "AttributeError"
            | "NameError"
            | "UnicodeDecodeError"
            | "UnicodeEncodeError"
            | "UnicodeTranslateError"
    )
}

// The methods that convert the built-in exception `class` to text, as far as
// it defines them itself, which the stubs leave out.
fn texts(class: &str) -> &'static [Dunder] {
    match class {
        "BaseException" => &[Dunder::Repr, Dunder::Str],
        "ImportError"
        | "KeyError"
        | "OSError"
        | "SyntaxError"
        | "UnicodeDecodeError"
        | "UnicodeEncodeError"
        | "UnicodeTranslateError" => &[Dunder::Str],
        _ => &[],
    }
}

/// The name of the built-in exception class, or the one of `asyncio`, that `ty`
/// is or is an instance of. Add it and the classes it derives from to `known`.
pub(crate) fn hierarchy<'db>(
    model: &SemanticModel<'db>,
    ty: Type<'db>,
    known: &mut HashMap<&'static str, Builtin>,
) -> Option<&'static str> {
    let (db, environment) = (model.db(), model.program_environment());
    let definition = |ty: Type<'db>| ty.definition(db, &environment)?.definition();
    let root = definition(KnownClass::BaseException.to_instance(db, &environment))?;
    let definition = definition(ty)?;
    let builtin = definition.file(db) == root.file(db);
    let library = || {
        let file = definition.program_file(db).resolver_file(db);
        let module = ty_module_resolver::file_to_module(db, file)?;
        library::standard_module(db, module).filter(|name| name == "asyncio.exceptions")
    };
    if !builtin && library().is_none() {
        return None;
    }
    let DefinitionKind::Class(class) = definition.kind(db) else {
        return None;
    };
    let module = parsed::parsed_module(db, definition.python_file(db)).load(db);
    let class = class.node(&module);
    let named = |&name: &&str| name == class.name.as_str();
    let name = if builtin {
        builtins::python_builtins(u8::MAX, false)
            .find(|name| named(name) && builtins::is_exception(name, u8::MAX))?
    } else {
        ["CancelledError", "InvalidStateError"]
            .into_iter()
            .find(named)?
    };
    if !known.contains_key(name) {
        let source = SemanticModel::new(db, definition.program_file(db));
        let base = class.bases().first().map(|base| match base {
            Expr::Subscript(subscript) => subscript.value.as_ref(),
            _ => base,
        });
        let base = base.and_then(|base| base.inferred_type(&source));
        let base = base.and_then(|base| hierarchy(&source, base, known));
        let mut members = classes::names(&source, class);
        if initializes(name) {
            members.insert("__init__".to_owned());
        }
        // Stubs declare these only as `@overload`, which `classes::names` skips.
        if name == "BaseExceptionGroup" {
            members.extend(["derive", "split", "subgroup"].map(str::to_owned));
        }
        members.extend(texts(name).iter().map(Dunder::to_string));
        known.insert(name, Builtin { base, members });
    }
    Some(name)
}

/// Report whether every value of `ty` is an instance of the built-in
/// exception `class`.
pub(crate) fn instance_of(model: &SemanticModel, ty: Type, class: &str) -> bool {
    if let Type::Union(union) = ty {
        let mut parts = union.elements(model.db()).iter();
        return parts.all(|&part| instance_of(model, part, class));
    }
    if let Type::Intersection(intersection) = ty {
        let mut parts = intersection.iter_positive(model.db());
        return parts.any(|part| instance_of(model, part, class));
    }
    let mut known = HashMap::new();
    let found = hierarchy(model, ty, &mut known);
    iter::successors(found, |name| known[name].base).any(|name| name == class)
}

/// The nearest built-in exception class of the instances of `ty`.
pub(crate) fn nearest(model: &SemanticModel, ty: Type) -> Option<&'static str> {
    hierarchy(model, ty, &mut HashMap::new())
}

/// An attribute of every exception, or of every one of a built-in class, that
/// the emitter translates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attribute {
    Args,
    Cause,
    Code,
    // The `value` of a `StopIteration`.
    Value,
    // Only groups have these, and they can only be read.
    Message,
    Exceptions,
}

impl Attribute {
    pub(crate) fn named(name: &str) -> Option<Self> {
        match name {
            "args" => Some(Self::Args),
            "__cause__" => Some(Self::Cause),
            "code" => Some(Self::Code),
            "value" => Some(Self::Value),
            "message" => Some(Self::Message),
            "exceptions" => Some(Self::Exceptions),
            _ => None,
        }
    }
}

/// Report whether `name` is a method that only exception groups have, which
/// the emitter translates.
pub(crate) fn is_group_method(name: &str) -> bool {
    matches!(name, "split" | "subgroup" | "derive")
}

/// Report whether `class` is one of the group classes.
pub(crate) fn is_group(class: &str) -> bool {
    matches!(class, "BaseExceptionGroup" | "ExceptionGroup")
}

/// Report whether a value of `ty` can be an exception group. A part of a union
/// proves otherwise only when it is an instance of a built-in exception class
/// other than `BaseException`, `Exception` and the group classes, since those
/// can hold a group.
pub(crate) fn may_be_group(model: &SemanticModel, ty: Type) -> bool {
    if let Type::Union(union) = ty {
        let mut parts = union.elements(model.db()).iter();
        return parts.any(|&part| may_be_group(model, part));
    }
    let mut known = HashMap::new();
    !matches!(
        hierarchy(model, ty, &mut known),
        Some(name) if !is_group(name) && !matches!(name, "BaseException" | "Exception")
    )
}

/// The construct that keeps the emitter from passing `args` and `keywords`
/// to the constructor of `name`, a built-in exception or a class that takes
/// the arguments of one. `line` is the built-in classes that `name` is or
/// derives from.
pub(crate) fn untranslated(
    model: &SemanticModel,
    name: &str,
    line: &[&str],
    args: &[Expr],
    keywords: &[Keyword],
) -> Option<(TextRange, Unsupported)> {
    if let Some(keyword) = keywords.first() {
        let construct = "keyword argument of a built-in exception";
        return Some((keyword.range(), Unsupported::new(construct, true)));
    }
    // They keep several arguments in attributes of their own, which for the
    // `code` of `SystemExit` gives it a type that typeshed does not list.
    let several = match args {
        [] => None,
        [only] => Some(only).filter(|only| only.is_starred_expr()),
        [_, second, ..] => Some(second),
    };
    let special = |class: &&str| matches!(*class, "OSError" | "SyntaxError" | "SystemExit");
    if let Some(argument) = several.filter(|_| line.iter().any(special)) {
        let construct = format!("creating `{name}` with several arguments");
        return Some((argument.range(), Unsupported::new(construct, true)));
    }
    let [code] = args else {
        return None;
    };
    let (db, environment) = (model.db(), model.program_environment());
    let declared = [KnownClass::Int, KnownClass::Str, KnownClass::NoneType]
        .map(|class| class.to_instance(db, &environment));
    let declared = UnionType::from_elements(db, &environment, declared);
    let given = code.inferred_type(model)?;
    let other = line.contains(&"SystemExit") && !given.is_assignable_to(db, &environment, declared);
    other.then(|| {
        let construct =
            format!("creating `{name}` with a code that is not an `int`, a `str` or `None`");
        (code.range(), Unsupported::new(construct, false))
    })
}

/// The built-in exception class that `expr` names, followed by those it
/// derives from. ty rejects the names that the checked release lacks.
pub(crate) fn builtin_line(model: &SemanticModel, expr: &Expr) -> Option<Vec<&'static str>> {
    let Expr::Name(name) = expr else {
        return None;
    };
    if !analysis::builtin(model, expr, &name.id) {
        return None;
    }
    let ty = expr.inferred_type(model)?;
    // A generic class that an argument specializes is a `GenericAlias`.
    let class = matches!(ty, Type::ClassLiteral(_) | Type::GenericAlias(_));
    line(model, ty).filter(|_| class)
}

/// The built-in exception class that `ty` is or is an instance of, followed by
/// those it derives from.
pub(crate) fn line(model: &SemanticModel, ty: Type) -> Option<Vec<&'static str>> {
    let mut known = HashMap::new();
    let found = hierarchy(model, ty, &mut known)?;
    Some(iter::successors(Some(found), |name| known[name].base).collect())
}

/// Report whether the built-in exception class called `name` is or derives from
/// the one called `base`. A group class counts as an `Exception`.
pub(crate) fn derives(model: &SemanticModel, name: &str, base: &str) -> bool {
    struct Find<'n, 's>(&'n str, Option<&'s StmtClassDef>);
    impl<'s> Visitor<'s> for Find<'_, 's> {
        fn visit_stmt(&mut self, stmt: &'s Stmt) {
            match stmt {
                Stmt::ClassDef(class) if class.name == *self.0 => self.1 = Some(class),
                // The stub defines some classes only for the releases that have them.
                Stmt::If(_) => visitor::walk_stmt(self, stmt),
                _ => {}
            }
        }
    }
    let (db, environment) = (model.db(), model.program_environment());
    let root = KnownClass::BaseException.to_instance(db, &environment);
    let Some(root) = root
        .definition(db, &environment)
        .and_then(|root| root.definition())
    else {
        return false;
    };
    let module = parsed::parsed_module(db, root.python_file(db)).load(db);
    let mut find = Find(name, None);
    find.visit_body(module.suite());
    let source = SemanticModel::new(db, root.program_file(db));
    find.1
        .and_then(|class| class.inferred_type(&source))
        .and_then(|ty| line(&source, ty))
        .is_some_and(|line| line.contains(&base) || base == "Exception" && is_group(line[0]))
}

/// Report whether `suite` names the built-in `StopIteration`, or `next`, `send`
/// or `throw`, which raise it at the end of a generator. Only then can
/// a program raise it, so the emitter keeps the generators that it can
/// interrupt apart from the loops that it cannot.
pub(crate) fn names_stop_iteration(model: &SemanticModel, suite: &[Stmt]) -> bool {
    struct Names<'m, 'db> {
        model: &'m SemanticModel<'db>,
        found: bool,
    }
    impl<'a> Visitor<'a> for Names<'_, '_> {
        fn visit_expr(&mut self, expr: &'a Expr) {
            self.found |= analysis::builtin(self.model, expr, "StopIteration")
                || analysis::builtin(self.model, expr, "next")
                || matches!(expr, Expr::Attribute(attr)
                    if matches!(attr.attr.as_str(), "send" | "throw"));
            visitor::walk_expr(self, expr);
        }
    }
    let mut names = Names {
        model,
        found: false,
    };
    for stmt in suite {
        visitor::walk_stmt(&mut names, stmt);
    }
    names.found
}

/// Report whether support is planned for a class that `rt::ExceptionKind`
/// lacks, or return `None` for one it has.
pub(crate) fn missing(class: &str) -> Option<bool> {
    match class {
        // It has attributes that its constructor requires.
        "UnicodeTranslateError" => Some(true),
        // CPython raises it for a signal, which ends a native program.
        "KeyboardInterrupt" => Some(false),
        _ => None,
    }
}

/// Report whether support is planned for making an exception of `class`, or
/// return `None` when the emitter does it.
pub(crate) fn uncreatable(class: &str) -> Option<bool> {
    // The runtime raises these, but their constructors take five arguments.
    let detailed = matches!(class, "UnicodeDecodeError" | "UnicodeEncodeError");
    missing(class).or(detailed.then_some(true))
}

/// The expressions that name the classes of an `except` clause or an
/// `isinstance` call.
pub(crate) fn named(classes: &Expr) -> &[Expr] {
    match classes {
        Expr::Tuple(tuple) => &tuple.elts,
        class => slice::from_ref(class),
    }
}
