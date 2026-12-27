//! Decide which calls a native body may make.
//!
//! A native body has no Python frame of its own, so a function that reads
//! its caller's, such as `locals`, would read the frame of the body's
//! caller. Calls of Python code are safe, as it runs in its own frame. A
//! callable whose type does not tell what it runs may be such a function.

use ruff_db::parsed;
use ruff_python_ast::{Expr, ExprCall};
use ruff_text_size::Ranged as _;
use ty_module_resolver::Module;
use ty_python_core::definition::{Definition, DefinitionKind, ParameterDefinitionNodeKind};
use ty_python_semantic::{
    Db, ImportAliasResolution, SemanticModel,
    types::{KnownClass, Type, ide_support, list_members},
};

use super::Blocked;
use crate::analysis::{aliases::InferredType as _, dunder::Dunder};
use crate::rust_type;

/// The functions of the standard library that read or change the calling
/// frame, by module. Methods count by their name.
const READERS: &[(&str, &[&str])] = &[
    (
        "asyncio.graph",
        &[
            "capture_call_graph",
            "format_call_graph",
            "print_call_graph",
        ],
    ),
    ("bdb", &["set_trace"]),
    (
        "builtins",
        &[
            "breakpoint",
            "dir",
            "eval",
            "exec",
            "globals",
            "locals",
            "super",
            "vars",
        ],
    ),
    ("importlib.resources", &["files"]),
    ("importlib.resources._common", &["files"]),
    ("inspect", &["currentframe", "stack"]),
    (
        "logging",
        &[
            "critical",
            "debug",
            "error",
            "exception",
            "fatal",
            "findCaller",
            "info",
            "log",
            "warn",
            "warning",
        ],
    ),
    ("pdb", &["set_trace", "set_trace_async"]),
    (
        "sys",
        &["_getframe", "_getframemodulename", "breakpointhook"],
    ),
    (
        "traceback",
        &["extract_stack", "format_stack", "print_stack", "walk_stack"],
    ),
    ("_warnings", &["warn"]),
];

/// The classes of the standard library, by module, whose instances call
/// nothing that reads the calling frame.
const APART: &[(&str, &[&str])] = &[
    ("operator", &["attrgetter", "itemgetter"]),
    (
        "weakref",
        &["KeyedRef", "ReferenceType", "WeakMethod", "finalize"],
    ),
];

/// The decorators of the standard library, by module, that return the
/// function they wrap or something that calls it and nothing else.
const WRAPPERS: &[(&str, &[&str])] = &[
    ("abc", &["abstractmethod"]),
    ("builtins", &["classmethod", "staticmethod"]),
    ("contextlib", &["asynccontextmanager", "contextmanager"]),
    ("functools", &["cache", "lru_cache", "wraps"]),
    ("typing", &["final", "override"]),
    ("typing_extensions", &["final", "override"]),
];

/// Why a use of a function that reads the calling frame blocks a body.
pub(super) const READS_FRAME: &str = "a function that reads the calling frame";

/// Whether `ty` is a function that reads the calling frame.
pub(super) fn reads_frame(model: &SemanticModel, ty: Type) -> bool {
    matches!(
        ty,
        Type::FunctionLiteral(_) | Type::BoundMethod(_) | Type::ClassLiteral(_)
    ) && listed(model, ty, READERS)
}

// Whether `names` lists the definition of `ty`, in the standard library, by
// its module.
fn listed(model: &SemanticModel, ty: Type, names: &[(&str, &[&str])]) -> bool {
    let db = model.db();
    let Some(definition) = definition(model, ty).filter(|found| found.file(db).is_stub(db)) else {
        return false;
    };
    let (Some(name), Some(module)) = (definition.name(db), module_of(db, definition)) else {
        return false;
    };
    names.iter().any(|(listed, names)| {
        module.name(db).as_str() == *listed && names.contains(&name.as_str())
    })
}

fn module_of<'db>(db: &'db dyn Db, definition: Definition<'db>) -> Option<Module<'db>> {
    ty_module_resolver::file_to_module(db, definition.program_file(db).resolver_file(db))
}

/// Check that neither `call` nor a builtin that it passes a callable to
/// can call a function that reads the calling frame.
///
/// # Errors
///
/// Returns [`Blocked`] if the types cannot rule that out.
pub(super) fn check(model: &SemanticModel, call: &ExprCall) -> Result<(), Blocked> {
    let blocked = |expr: &Expr, ty: Type| {
        if rust_type::contains_dynamic(model.db(), ty) {
            Blocked::Dynamic(expr.range())
        } else {
            let reason = if reads_frame(model, ty) {
                READS_FRAME
            } else {
                "a callable that may read the calling frame"
            };
            Blocked::Proven(expr.range(), reason.to_owned())
        }
    };
    let Some(callee) = call.func.inferred_type(model) else {
        return Err(Blocked::Dynamic(call.func.range()));
    };
    if !runs_apart(model, &call.func, callee) {
        return Err(blocked(&call.func, callee));
    }
    if runs_python(model, callee) {
        return Ok(());
    }
    for (index, arg) in call.arguments.iter_source_order().enumerate() {
        let arg = arg.value();
        if let Some(ty) = arg.inferred_type(model)
            && (calls_argument(model, ty)
                || calls_unknown(model, ty) && !runs_apart(model, arg, ty))
            && may_call(model, call, index)
        {
            return Err(blocked(arg, ty));
        }
    }
    Ok(())
}

// Whether the callee of `call` may call its argument at `index`: whether
// the annotation of the parameter that takes it lets it, in any overload. One
// such as `object` or a type variable only passes the value on.
fn may_call(model: &SemanticModel, call: &ExprCall, index: usize) -> bool {
    let db = model.db();
    let mut matched = false;
    for signature in ide_support::call_signature_details(model, call) {
        let Some(argument) = signature
            .argument_to_parameter_mapping
            .get(index)
            .filter(|argument| argument.matched && !argument.parameters.is_empty())
        else {
            continue;
        };
        matched = true;
        let called = argument.parameters.iter().any(|parameter| {
            signature
                .parameters
                .get(parameter.index)
                .and_then(|parameter| parameter.definition)
                .is_none_or(|definition| lets_call(db, definition))
        });
        if called {
            return true;
        }
    }
    !matched
}

// Whether `ty` is a function or class of the standard library that may call
// what it is given by position, such as `operator.call`, or a value of a kind
// that this does not inspect.
fn calls_argument(model: &SemanticModel, ty: Type) -> bool {
    let db = model.db();
    match ty {
        Type::FunctionLiteral(_) | Type::BoundMethod(_) => {
            let Some(definition) =
                definition(model, ty).filter(|definition| definition.file(db).is_stub(db))
            else {
                return false;
            };
            let DefinitionKind::Function(function) = definition.kind(db) else {
                return false;
            };
            let module = parsed::parsed_module(db, definition.python_file(db)).load(db);
            let source = SemanticModel::new(db, definition.program_file(db));
            // A `__call__` method runs its unannotated `self`.
            definition.name(db).as_deref() == Some("__call__")
                || ide_support::function_definitions_rev(&source, function.node(&module))
                    .any(|definition| takes_callable(db, definition))
        }
        Type::ClassLiteral(_) => list_members::all_members(db, &model.program_environment(), ty)
            .into_iter()
            .filter(|member| member.name == <&str>::from(Dunder::Init) || member.name == "__new__")
            .any(|member| calls_argument(model, member.ty)),
        Type::Union(union) => union
            .elements(db)
            .iter()
            .any(|&item| calls_argument(model, item)),
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .any(|item| calls_argument(model, item)),
        Type::TypeAlias(alias) => calls_argument(model, alias.value_type(db)),
        // `calls_unknown` decides the first four. The others are not callable,
        // or call nothing that they are given.
        Type::Callable(_)
        | Type::NominalInstance(_)
        | Type::NewTypeInstance(_)
        | Type::ProtocolInstance(_)
        | Type::Never
        | Type::LiteralValue(_)
        | Type::EnumComplement(_)
        | Type::ModuleLiteral(_)
        | Type::TypedDict(_)
        | Type::TypeIs(_)
        | Type::TypeGuard(_)
        | Type::KnownInstance(_)
        | Type::SpecialForm(_) => false,
        _ => true,
    }
}

// Whether a positional parameter of the function `definition` takes a
// callable.
fn takes_callable(db: &dyn Db, definition: Definition) -> bool {
    let DefinitionKind::Function(function) = definition.kind(db) else {
        return false;
    };
    let module = parsed::parsed_module(db, definition.python_file(db)).load(db);
    let model = SemanticModel::new(db, definition.program_file(db));
    let parameters = &function.node(&module).parameters;
    parameters
        .posonlyargs
        .iter()
        .chain(&parameters.args)
        .map(|parameter| &parameter.parameter)
        .chain(parameters.vararg.as_deref())
        .filter_map(|parameter| parameter.annotation()?.inferred_type(&model))
        .any(|ty| annotates_callable(&model, ty))
}

// Whether the annotation of the parameter `definition` lets its function
// call the argument.
fn lets_call(db: &dyn Db, definition: Definition) -> bool {
    let DefinitionKind::Parameter(kind) = definition.kind(db) else {
        return true;
    };
    let module = parsed::parsed_module(db, definition.python_file(db)).load(db);
    let parameter = match kind {
        ParameterDefinitionNodeKind::Parameter(parameter) => &parameter.node(&module).parameter,
        ParameterDefinitionNodeKind::VariadicPositionalParameter(parameter)
        | ParameterDefinitionNodeKind::VariadicKeywordParameter(parameter) => {
            parameter.node(&module)
        }
    };
    let Some(annotation) = parameter.annotation() else {
        return true;
    };
    // `**kwargs: P.kwargs` hands the argument to a function that may call it,
    // such as `sorted` with its `key`.
    if matches!(
        kind,
        ParameterDefinitionNodeKind::VariadicKeywordParameter(_)
    ) && annotation.is_attribute_expr()
    {
        return true;
    }
    let model = SemanticModel::new(db, definition.program_file(db));
    annotation
        .inferred_type(&model)
        .is_none_or(|ty| rust_type::contains_dynamic(db, ty) || annotates_callable(&model, ty))
}

// Whether a parameter annotated with `ty` takes a callable to call it. One
// annotated with `type`, as `issubclass` has, takes a class to inspect it.
fn annotates_callable(model: &SemanticModel, ty: Type) -> bool {
    let db = model.db();
    match ty {
        Type::Union(union) => union
            .elements(db)
            .iter()
            .any(|&item| annotates_callable(model, item)),
        Type::TypeAlias(alias) => annotates_callable(model, alias.value_type(db)),
        _ => {
            ty != KnownClass::Type.to_instance(db, &model.program_environment())
                && calls_unknown(model, ty)
        }
    }
}

// Whether the type of a callable names what it runs, and that is not a
// function that reads the calling frame.
fn runs_apart(model: &SemanticModel, expr: &Expr, ty: Type) -> bool {
    apart(model, ty) || wraps_function(model, expr)
}

fn apart(model: &SemanticModel, ty: Type) -> bool {
    let db = model.db();
    let environment = model.program_environment();
    match ty {
        Type::Never
        | Type::KnownBoundMethod(_)
        | Type::WrapperDescriptor(_)
        | Type::DataclassDecorator(_)
        | Type::DataclassTransformer(_)
        | Type::KnownInstance(_)
        | Type::SpecialForm(_)
        | Type::GenericAlias(_) => true,
        Type::FunctionLiteral(_) | Type::ClassLiteral(_) => !reads_frame(model, ty),
        // A callable of the standard library's, such as a `partial`, calls
        // what it holds.
        Type::BoundMethod(_) => {
            !reads_frame(model, ty)
                && (runs_python(model, ty)
                    || definition(model, ty)
                        .and_then(|method| method.name(db))
                        .as_deref()
                        != Some("__call__"))
        }
        Type::SubclassOf(_) => !KnownClass::Super
            .to_subclass_of(db, &environment)
            .is_assignable_to(db, &environment, ty),
        Type::Union(union) => union.elements(db).iter().all(|&item| apart(model, item)),
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .any(|item| apart(model, item)),
        Type::TypeAlias(alias) => apart(model, alias.value_type(db)),
        Type::NominalInstance(_) | Type::NewTypeInstance(_) => keeps_frame(model, ty),
        _ => false,
    }
}

// Whether a call of an instance of type `ty` runs in a frame of its own or
// calls nothing that reads one.
fn keeps_frame(model: &SemanticModel, ty: Type) -> bool {
    listed(model, ty, APART)
        || call_method(model, ty).is_some_and(|method| runs_python(model, method))
}

// Whether `ty` is defined in Python source, whose calls run in a frame of
// their own.
fn runs_python(model: &SemanticModel, ty: Type) -> bool {
    let db = model.db();
    definition(model, ty).is_some_and(|definition| !definition.file(db).is_stub(db))
}

fn definition<'db>(model: &SemanticModel<'db>, ty: Type<'db>) -> Option<Definition<'db>> {
    ty.definition(model.db(), &model.program_environment())?
        .definition()
}

// Whether a value of type `ty` can be called, but its type does not tell
// what it runs.
fn calls_unknown(model: &SemanticModel, ty: Type) -> bool {
    let db = model.db();
    match ty {
        Type::Callable(_) => true,
        Type::Union(union) => union
            .elements(db)
            .iter()
            .any(|&item| calls_unknown(model, item)),
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .any(|item| calls_unknown(model, item)),
        Type::TypeAlias(alias) => calls_unknown(model, alias.value_type(db)),
        Type::NominalInstance(_) | Type::NewTypeInstance(_) | Type::ProtocolInstance(_) => {
            call_method(model, ty).is_some() && !keeps_frame(model, ty)
        }
        Type::BoundMethod(_) | Type::FunctionLiteral(_) => !apart(model, ty),
        _ => false,
    }
}

fn call_method<'db>(model: &SemanticModel<'db>, ty: Type<'db>) -> Option<Type<'db>> {
    list_members::all_members(model.db(), &model.program_environment(), ty)
        .into_iter()
        .find(|member| member.name == "__call__")
        .map(|member| member.ty)
}

// Whether `expr` names a function or method that only `WRAPPERS` decorate.
fn wraps_function(model: &SemanticModel, expr: &Expr) -> bool {
    let db = model.db();
    let definitions = match expr {
        Expr::Name(name) => ide_support::definitions_for_name(
            model,
            name.id.as_str(),
            name.into(),
            ImportAliasResolution::ResolveAliases,
        ),
        Expr::Attribute(attribute) => ide_support::definitions_for_attribute(model, attribute),
        _ => return false,
    };
    !definitions.is_empty()
        && definitions.iter().all(|definition| {
            let Some(definition) = definition.definition() else {
                return false;
            };
            let DefinitionKind::Function(function) = definition.kind(db) else {
                return false;
            };
            let module = parsed::parsed_module(db, definition.python_file(db)).load(db);
            let model = SemanticModel::new(db, definition.program_file(db));
            !definition.file(db).is_stub(db)
                && function
                    .node(&module)
                    .decorator_list
                    .iter()
                    .all(|decorator| {
                        let decorator = match &decorator.expression {
                            Expr::Call(call) => &*call.func,
                            expr => expr,
                        };
                        decorator
                            .inferred_type(&model)
                            .is_some_and(|ty| listed(&model, ty, WRAPPERS))
                    })
        })
}
