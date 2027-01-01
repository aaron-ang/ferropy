//! The standard library names that the native runtime provides.
//!
//! This table is the only list of them. The strict gate accepts a name that
//! is listed, and the emitter calls the runtime item at `path`. A name that
//! is not listed is rejected where a program imports or reads it. Names that
//! a release lacks are type errors that ty reports, so the table lists every
//! release's names.

use ruff_python_ast::{Expr, PythonVersion, StmtImportFrom};
use ty_module_resolver::{Db, Module, ResolverFile, SearchPath};
use ty_python_semantic::{SemanticModel, types::Type};

use crate::{analysis::aliases::InferredType, rust_type::RustType};

/// How the emitter converts an argument of a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Conversion {
    /// Any value, boxed.
    Value,
    /// A number that the runtime reads as a `float`, through `__float__` and
    /// `__index__` for an object.
    Real,
    /// An integer that the runtime reads through `__index__`.
    Whole,
    /// An `int` or a `bool`, and no other value.
    Integer,
    /// A number that the runtime converts itself, in the order that the
    /// function reads its arguments.
    Deferred,
    /// An iterable, which the runtime reads item by item.
    Iterable,
    /// The argument of a rounding function: a number, which gives an `int`,
    /// or an object, which gives the result of its method.
    Rounded,
}

/// How a call can pass a parameter, as typeshed declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Only by position.
    PositionalOnly,
    /// By position or by name.
    Positional,
    /// Only by name.
    KeywordOnly,
    /// The positional arguments that no other parameter takes, as `*args`.
    Rest,
}

/// A parameter of a function that the runtime provides.
#[derive(Debug)]
pub(crate) struct Parameter {
    /// The name that a keyword argument passes.
    pub(crate) name: &'static str,
    /// How the emitter converts the argument.
    pub(crate) conversion: Conversion,
    /// How a call can pass the argument.
    pub(crate) kind: Kind,
    /// Whether a call must pass the argument. A missing optional argument is
    /// `None` in the runtime, which the runtime replaces with its default.
    pub(crate) required: bool,
    /// The first release whose function takes the argument.
    pub(crate) since: PythonVersion,
}

/// A function that the runtime provides.
#[derive(Debug)]
pub(crate) struct Function {
    /// The module that Python defines the function in. Two names that are
    /// one function, such as `math.gcd` and `math.integer.gcd`, share it.
    pub(crate) module: &'static str,
    /// The name that Python gives the function, whatever an import calls it.
    pub(crate) name: &'static str,
    /// The parameters, in order.
    pub(crate) parameters: &'static [Parameter],
    /// The Rust representation of the result. A rounding function of a value
    /// that is not a number gives a `Value`, which the caller converts.
    pub(crate) returns: RustType,
    /// The runtime function, relative to `rt`, which returns a `Result`. A
    /// rounding function's runtime function for an object is `{path}_value`.
    pub(crate) path: &'static str,
    /// Whether the runtime takes the interpreter's `Python` as the last
    /// argument.
    pub(crate) python: bool,
    /// What the emitter translates a call into by its arguments, for a function
    /// that is not a value. The table lists every parameter of such a function,
    /// also those that the strict gate rejects.
    pub(crate) operation: Option<Operation>,
}

/// A function of `asyncio`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    Run,
    CreateTask,
    Gather,
    Sleep,
}

impl Operation {
    /// The keywords that the emitter translates.
    pub(crate) fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Run | Self::CreateTask => &[],
            Self::Gather => &["return_exceptions"],
            Self::Sleep => &["result"],
        }
    }
}

/// A name that the runtime provides.
#[derive(Debug)]
pub(crate) enum Item {
    /// A value that the runtime reads by path. `call` marks a path that is a
    /// function, called without arguments. `ty` is the representation of the
    /// value; an `int` is an `i64` in the runtime and converts to `PyInt`.
    Constant {
        ty: RustType,
        path: &'static str,
        call: bool,
    },
    /// A function.
    Function(&'static Function),
    /// A submodule. Its names are listed under its full name in `MODULES`.
    Module,
    /// A class that only annotations can name.
    Annotation,
    /// A name that only a class statement can use, which the analysis of the
    /// class reads.
    ClassSyntax,
}

const fn parameter(
    name: &'static str,
    conversion: Conversion,
    kind: Kind,
    required: bool,
) -> Parameter {
    Parameter {
        name,
        conversion,
        kind,
        required,
        since: PythonVersion::PY311,
    }
}

// The names that each module provides, by module. `builtins` is the module
// of the builtin functions that a name refers to when no code binds it.
static MODULES: &[(&str, &[(&str, Item)])] = &[
    (
        "asyncio",
        &[
            ("run", Item::Function(&RUN)),
            ("create_task", Item::Function(&CREATE_TASK)),
            ("gather", Item::Function(&GATHER)),
            ("sleep", Item::Function(&SLEEP)),
            (
                "CancelledError",
                constant(
                    RustType::Class,
                    "Class::Program(rt::ExceptionKind::CancelledError.class())",
                ),
            ),
            (
                "InvalidStateError",
                constant(
                    RustType::Class,
                    "Class::Program(rt::ExceptionKind::InvalidStateError.class())",
                ),
            ),
            ("Future", Item::Annotation),
            ("Task", Item::Annotation),
        ],
    ),
    ("builtins", &[("input", Item::Function(&INPUT))]),
    (
        "dataclasses",
        &[
            ("KW_ONLY", Item::ClassSyntax),
            ("dataclass", Item::ClassSyntax),
            ("field", Item::ClassSyntax),
        ],
    ),
    (
        "enum",
        &[
            ("Enum", Item::ClassSyntax),
            ("auto", Item::ClassSyntax),
            ("unique", Item::ClassSyntax),
        ],
    ),
    (
        "sys",
        &[
            (
                "argv",
                Item::Constant {
                    ty: RustType::List,
                    path: "sys::argv",
                    call: true,
                },
            ),
            (
                "maxsize",
                Item::Constant {
                    ty: RustType::Int,
                    path: "sys::MAXSIZE",
                    call: false,
                },
            ),
            ("exit", Item::Function(&EXIT)),
        ],
    ),
    (
        "weakref",
        &[
            ("ref", constant(RustType::Class, "Class::WeakRef")),
            ("ReferenceType", constant(RustType::Class, "Class::WeakRef")),
        ],
    ),
    (
        "math",
        &[
            ("e", constant(RustType::F64, "math::E")),
            ("pi", constant(RustType::F64, "math::PI")),
            ("tau", constant(RustType::F64, "math::TAU")),
            ("inf", constant(RustType::F64, "math::INF")),
            (
                "nan",
                Item::Constant {
                    ty: RustType::F64,
                    path: "math::nan",
                    call: true,
                },
            ),
            ("acos", Item::Function(&ACOS)),
            ("acosh", Item::Function(&ACOSH)),
            ("asin", Item::Function(&ASIN)),
            ("asinh", Item::Function(&ASINH)),
            ("atan", Item::Function(&ATAN)),
            ("atan2", Item::Function(&ATAN2)),
            ("atanh", Item::Function(&ATANH)),
            ("cbrt", Item::Function(&CBRT)),
            ("ceil", Item::Function(&CEIL)),
            ("comb", Item::Function(&COMB)),
            ("copysign", Item::Function(&COPYSIGN)),
            ("cos", Item::Function(&COS)),
            ("cosh", Item::Function(&COSH)),
            ("degrees", Item::Function(&DEGREES)),
            ("dist", Item::Function(&DIST)),
            ("erf", Item::Function(&ERF)),
            ("erfc", Item::Function(&ERFC)),
            ("exp", Item::Function(&EXP)),
            ("exp2", Item::Function(&EXP2)),
            ("expm1", Item::Function(&EXPM1)),
            ("fabs", Item::Function(&FABS)),
            ("factorial", Item::Function(&FACTORIAL)),
            ("floor", Item::Function(&FLOOR)),
            ("fma", Item::Function(&FMA)),
            ("fmax", Item::Function(&FMAX)),
            ("fmin", Item::Function(&FMIN)),
            ("fmod", Item::Function(&FMOD)),
            ("frexp", Item::Function(&FREXP)),
            ("fsum", Item::Function(&FSUM)),
            ("gamma", Item::Function(&GAMMA)),
            ("gcd", Item::Function(&GCD)),
            ("hypot", Item::Function(&HYPOT)),
            ("integer", Item::Module),
            ("isclose", Item::Function(&ISCLOSE)),
            ("isfinite", Item::Function(&ISFINITE)),
            ("isinf", Item::Function(&ISINF)),
            ("isnan", Item::Function(&ISNAN)),
            ("isnormal", Item::Function(&ISNORMAL)),
            ("isqrt", Item::Function(&ISQRT)),
            ("issubnormal", Item::Function(&ISSUBNORMAL)),
            ("lcm", Item::Function(&LCM)),
            ("ldexp", Item::Function(&LDEXP)),
            ("lgamma", Item::Function(&LGAMMA)),
            ("log", Item::Function(&LOG)),
            ("log10", Item::Function(&LOG10)),
            ("log1p", Item::Function(&LOG1P)),
            ("log2", Item::Function(&LOG2)),
            ("modf", Item::Function(&MODF)),
            ("nextafter", Item::Function(&NEXTAFTER)),
            ("perm", Item::Function(&PERM)),
            ("pow", Item::Function(&POW)),
            ("prod", Item::Function(&PROD)),
            ("radians", Item::Function(&RADIANS)),
            ("remainder", Item::Function(&REMAINDER)),
            ("signbit", Item::Function(&SIGNBIT)),
            ("sin", Item::Function(&SIN)),
            ("sinh", Item::Function(&SINH)),
            ("sqrt", Item::Function(&SQRT)),
            ("sumprod", Item::Function(&SUMPROD)),
            ("tan", Item::Function(&TAN)),
            ("tanh", Item::Function(&TANH)),
            ("trunc", Item::Function(&TRUNC)),
            ("ulp", Item::Function(&ULP)),
        ],
    ),
    (
        "math.integer",
        &[
            ("comb", Item::Function(&COMB)),
            ("factorial", Item::Function(&FACTORIAL)),
            ("gcd", Item::Function(&GCD)),
            ("isqrt", Item::Function(&ISQRT)),
            ("lcm", Item::Function(&LCM)),
            ("perm", Item::Function(&PERM)),
        ],
    ),
];

const fn constant(ty: RustType, path: &'static str) -> Item {
    Item::Constant {
        ty,
        path,
        call: false,
    }
}

// A parameter that only position passes and that is required.
const fn only(name: &'static str, conversion: Conversion) -> Parameter {
    parameter(name, conversion, Kind::PositionalOnly, true)
}

// A parameter that position or name passes and that is required.
const fn either(name: &'static str, conversion: Conversion) -> Parameter {
    parameter(name, conversion, Kind::Positional, true)
}

// A keyword-only parameter with a default.
const fn named(name: &'static str, conversion: Conversion) -> Parameter {
    parameter(name, conversion, Kind::KeywordOnly, false)
}

// A positional-only parameter with a default.
const fn defaulted(name: &'static str, conversion: Conversion) -> Parameter {
    parameter(name, conversion, Kind::PositionalOnly, false)
}

// The positional arguments that no other parameter takes.
const fn rest(name: &'static str, conversion: Conversion) -> Parameter {
    parameter(name, conversion, Kind::Rest, false)
}

macro_rules! function {
    ($item:ident = $module:literal, $name:literal, [$($parameter:expr),* $(,)?], $returns:expr, $path:literal) => {
        static $item: Function = Function {
            module: $module,
            name: $name,
            parameters: &[$($parameter),*],
            returns: $returns,
            path: $path,
            python: false,
            operation: None,
        };
    };
    ($item:ident = $module:literal, $name:literal, [$($parameter:expr),* $(,)?], $returns:expr, $path:literal, python) => {
        static $item: Function = Function {
            module: $module,
            name: $name,
            parameters: &[$($parameter),*],
            returns: $returns,
            path: $path,
            python: true,
            operation: None,
        };
    };
}

// A function of `asyncio`, a call of which the emitter translates itself.
const fn asyncio(
    name: &'static str,
    parameters: &'static [Parameter],
    returns: RustType,
    path: &'static str,
    operation: Operation,
) -> Function {
    Function {
        module: "asyncio",
        name,
        parameters,
        returns,
        path,
        python: false,
        operation: Some(operation),
    }
}

static RUN: Function = asyncio(
    "run",
    &[
        either("main", Conversion::Value),
        named("debug", Conversion::Value),
        Parameter {
            since: PythonVersion::PY312,
            ..named("loop_factory", Conversion::Value)
        },
    ],
    RustType::Value,
    "asyncio::run",
    Operation::Run,
);
static CREATE_TASK: Function = asyncio(
    "create_task",
    &[
        either("coro", Conversion::Value),
        named("name", Conversion::Value),
        named("context", Conversion::Value),
        Parameter {
            since: PythonVersion::PY314,
            ..named("eager_start", Conversion::Value)
        },
    ],
    RustType::Future,
    "asyncio::create_task",
    Operation::CreateTask,
);
static GATHER: Function = asyncio(
    "gather",
    &[
        rest("coros_or_futures", Conversion::Value),
        named("return_exceptions", Conversion::Value),
    ],
    RustType::Future,
    "asyncio::gather",
    Operation::Gather,
);
static SLEEP: Function = asyncio(
    "sleep",
    &[
        either("delay", Conversion::Value),
        parameter("result", Conversion::Value, Kind::Positional, false),
    ],
    RustType::Coroutine,
    "asyncio::sleep",
    Operation::Sleep,
);

function!(
    INPUT = "builtins",
    "input",
    [defaulted("prompt", Conversion::Value)],
    RustType::String,
    "stdio::input"
);
function!(
    EXIT = "sys",
    "exit",
    [defaulted("status", Conversion::Value)],
    RustType::None,
    "sys::exit"
);

function!(
    ACOS = "math",
    "acos",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::acos"
);
function!(
    ACOSH = "math",
    "acosh",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::acosh"
);
function!(
    ASIN = "math",
    "asin",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::asin"
);
function!(
    ASINH = "math",
    "asinh",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::asinh"
);
function!(
    ATAN = "math",
    "atan",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::atan"
);
function!(
    ATAN2 = "math",
    "atan2",
    [only("y", Conversion::Real), only("x", Conversion::Real)],
    RustType::F64,
    "math::atan2"
);
function!(
    ATANH = "math",
    "atanh",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::atanh"
);
function!(
    CBRT = "math",
    "cbrt",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::cbrt"
);
function!(
    CEIL = "math",
    "ceil",
    [only("x", Conversion::Rounded)],
    RustType::Value,
    "math::ceil"
);
function!(
    COMB = "math",
    "comb",
    [only("n", Conversion::Whole), only("k", Conversion::Whole)],
    RustType::Int,
    "math::comb"
);
function!(
    COPYSIGN = "math",
    "copysign",
    [only("x", Conversion::Real), only("y", Conversion::Real)],
    RustType::F64,
    "math::copysign"
);
function!(
    COS = "math",
    "cos",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::cos"
);
function!(
    COSH = "math",
    "cosh",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::cosh"
);
function!(
    DEGREES = "math",
    "degrees",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::degrees"
);
function!(
    DIST = "math",
    "dist",
    [
        only("p", Conversion::Iterable),
        only("q", Conversion::Iterable)
    ],
    RustType::F64,
    "math::dist"
);
function!(
    ERF = "math",
    "erf",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::erf"
);
function!(
    ERFC = "math",
    "erfc",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::erfc"
);
function!(
    EXP = "math",
    "exp",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::exp"
);
function!(
    EXP2 = "math",
    "exp2",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::exp2"
);
function!(
    EXPM1 = "math",
    "expm1",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::expm1"
);
function!(
    FABS = "math",
    "fabs",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::fabs"
);
function!(
    FACTORIAL = "math",
    "factorial",
    [only("n", Conversion::Whole)],
    RustType::Int,
    "math::factorial"
);
function!(
    FLOOR = "math",
    "floor",
    [only("x", Conversion::Rounded)],
    RustType::Value,
    "math::floor"
);
function!(
    FMA = "math",
    "fma",
    [
        only("x", Conversion::Real),
        only("y", Conversion::Real),
        only("z", Conversion::Real)
    ],
    RustType::F64,
    "math::fma"
);
function!(
    FMAX = "math",
    "fmax",
    [only("x", Conversion::Real), only("y", Conversion::Real)],
    RustType::F64,
    "math::fmax"
);
function!(
    FMIN = "math",
    "fmin",
    [only("x", Conversion::Real), only("y", Conversion::Real)],
    RustType::F64,
    "math::fmin"
);
function!(
    FMOD = "math",
    "fmod",
    [only("x", Conversion::Real), only("y", Conversion::Real)],
    RustType::F64,
    "math::fmod"
);
function!(
    FREXP = "math",
    "frexp",
    [only("x", Conversion::Real)],
    RustType::Tuple,
    "math::frexp"
);
function!(
    FSUM = "math",
    "fsum",
    [only("seq", Conversion::Iterable)],
    RustType::F64,
    "math::fsum"
);
function!(
    GAMMA = "math",
    "gamma",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::gamma"
);
function!(
    GCD = "math",
    "gcd",
    [rest("integers", Conversion::Whole)],
    RustType::Int,
    "math::gcd"
);
function!(
    HYPOT = "math",
    "hypot",
    [rest("coordinates", Conversion::Real)],
    RustType::F64,
    "math::hypot"
);
function!(
    ISCLOSE = "math",
    "isclose",
    [
        either("a", Conversion::Real),
        either("b", Conversion::Real),
        named("rel_tol", Conversion::Real),
        named("abs_tol", Conversion::Real)
    ],
    RustType::Bool,
    "math::isclose"
);
function!(
    ISFINITE = "math",
    "isfinite",
    [only("x", Conversion::Real)],
    RustType::Bool,
    "math::isfinite"
);
function!(
    ISINF = "math",
    "isinf",
    [only("x", Conversion::Real)],
    RustType::Bool,
    "math::isinf"
);
function!(
    ISNAN = "math",
    "isnan",
    [only("x", Conversion::Real)],
    RustType::Bool,
    "math::isnan"
);
function!(
    ISNORMAL = "math",
    "isnormal",
    [only("x", Conversion::Real)],
    RustType::Bool,
    "math::isnormal"
);
function!(
    ISQRT = "math",
    "isqrt",
    [only("n", Conversion::Whole)],
    RustType::Int,
    "math::isqrt"
);
function!(
    ISSUBNORMAL = "math",
    "issubnormal",
    [only("x", Conversion::Real)],
    RustType::Bool,
    "math::issubnormal"
);
function!(
    LCM = "math",
    "lcm",
    [rest("integers", Conversion::Whole)],
    RustType::Int,
    "math::lcm"
);
function!(
    LDEXP = "math",
    "ldexp",
    [only("x", Conversion::Real), only("i", Conversion::Integer)],
    RustType::F64,
    "math::ldexp"
);
function!(
    LGAMMA = "math",
    "lgamma",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::lgamma"
);
function!(
    LOG = "math",
    "log",
    [
        only("x", Conversion::Deferred),
        defaulted("base", Conversion::Deferred)
    ],
    RustType::F64,
    "math::log",
    python
);
function!(
    LOG10 = "math",
    "log10",
    [only("x", Conversion::Deferred)],
    RustType::F64,
    "math::log10",
    python
);
function!(
    LOG1P = "math",
    "log1p",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::log1p"
);
function!(
    LOG2 = "math",
    "log2",
    [only("x", Conversion::Deferred)],
    RustType::F64,
    "math::log2",
    python
);
function!(
    MODF = "math",
    "modf",
    [only("x", Conversion::Real)],
    RustType::Tuple,
    "math::modf"
);
function!(
    NEXTAFTER = "math",
    "nextafter",
    [
        only("x", Conversion::Real),
        only("y", Conversion::Real),
        Parameter {
            since: PythonVersion::PY312,
            ..named("steps", Conversion::Whole)
        }
    ],
    RustType::F64,
    "math::nextafter"
);
function!(
    PERM = "math",
    "perm",
    [
        only("n", Conversion::Whole),
        defaulted("k", Conversion::Whole)
    ],
    RustType::Int,
    "math::perm"
);
function!(
    POW = "math",
    "pow",
    [only("x", Conversion::Real), only("y", Conversion::Real)],
    RustType::F64,
    "math::pow"
);
function!(
    PROD = "math",
    "prod",
    [
        only("iterable", Conversion::Iterable),
        named("start", Conversion::Value)
    ],
    RustType::Value,
    "math::prod",
    python
);
function!(
    RADIANS = "math",
    "radians",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::radians"
);
function!(
    REMAINDER = "math",
    "remainder",
    [only("x", Conversion::Real), only("y", Conversion::Real)],
    RustType::F64,
    "math::remainder"
);
function!(
    SIGNBIT = "math",
    "signbit",
    [only("x", Conversion::Real)],
    RustType::Bool,
    "math::signbit"
);
function!(
    SIN = "math",
    "sin",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::sin"
);
function!(
    SINH = "math",
    "sinh",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::sinh"
);
function!(
    SQRT = "math",
    "sqrt",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::sqrt"
);
function!(
    SUMPROD = "math",
    "sumprod",
    [
        only("p", Conversion::Iterable),
        only("q", Conversion::Iterable)
    ],
    RustType::Value,
    "math::sumprod",
    python
);
function!(
    TAN = "math",
    "tan",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::tan"
);
function!(
    TANH = "math",
    "tanh",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::tanh"
);
function!(
    TRUNC = "math",
    "trunc",
    [only("x", Conversion::Rounded)],
    RustType::Value,
    "math::trunc"
);
function!(
    ULP = "math",
    "ulp",
    [only("x", Conversion::Real)],
    RustType::F64,
    "math::ulp"
);

/// Return the item that `module` provides under `name`, if any.
pub(crate) fn item(module: &str, name: &str) -> Option<&'static Item> {
    MODULES
        .iter()
        .find(|(listed, _)| *listed == module)?
        .1
        .iter()
        .find(|(item, _)| *item == name)
        .map(|(_, found)| found)
}

/// Return the function that `module` provides under `name`, if any.
pub(crate) fn function(module: &str, name: &str) -> Option<&'static Function> {
    match item(module, name)? {
        Item::Function(function) => Some(function),
        Item::Constant { .. } | Item::Module | Item::Annotation | Item::ClassSyntax => None,
    }
}

/// Return the function that `import` takes as `name` from a module of the
/// standard library.
pub(crate) fn imported(
    model: &SemanticModel,
    import: &StmtImportFrom,
    name: &str,
) -> Option<&'static Function> {
    let module = model.resolve_module(import.module.as_deref(), import.level)?;
    function(&standard(model, module)?, name)
}

/// Return the name of the listed module of the standard library that `expr`
/// evaluates to.
pub(crate) fn module_of(model: &SemanticModel, expr: &Expr) -> Option<String> {
    let Some(Type::ModuleLiteral(literal)) = expr.inferred_type(model) else {
        return None;
    };
    standard(model, literal.module(model.db()))
}

/// Return the name of `module` if it is part of the standard library.
pub(crate) fn standard_module(db: &dyn Db, module: Module) -> Option<String> {
    let path = module.search_path(db);
    path.is_some_and(SearchPath::is_standard_library)
        .then(|| module.name(db).to_string())
}

/// Return the name of `module` if it is a listed module of the standard
/// library, and not one of the program that shares the name.
pub(crate) fn standard(model: &SemanticModel, module: Module) -> Option<String> {
    standard_module(model.db(), module)
        .filter(|name| MODULES.iter().any(|(listed, _)| listed == name))
}

impl Function {
    /// Return the index of the parameter that the positional argument at `index`
    /// binds, if the function takes one.
    pub(crate) fn position(&self, index: usize) -> Option<usize> {
        match self.parameters.get(index).map(|parameter| parameter.kind) {
            Some(Kind::PositionalOnly | Kind::Positional) => Some(index),
            _ => self
                .parameters
                .iter()
                .position(|parameter| parameter.kind == Kind::Rest),
        }
    }

    /// Report whether a keyword argument of the name `name` binds a parameter.
    pub(crate) fn accepts_keyword(&self, name: &str) -> bool {
        self.parameters.iter().any(|parameter| {
            parameter.name == name && matches!(parameter.kind, Kind::Positional | Kind::KeywordOnly)
        })
    }
}

/// Report whether `callee` is a function that a listed module of the standard
/// library other than `builtins` defines, by its type. The function may be one
/// that the runtime does not provide, so the caller decides what the call can
/// run.
pub(crate) fn standard_callee(model: &SemanticModel, callee: &Expr) -> bool {
    let Some(ty @ Type::FunctionLiteral(_)) = callee.inferred_type(model) else {
        return false;
    };
    let db = model.db();
    let environment = model.program_environment();
    let Some(definition) = ty
        .definition(db, &environment)
        .and_then(|definition| definition.definition())
    else {
        return false;
    };
    let resolver = ResolverFile::new(
        db,
        definition.file(db),
        model.program_file().resolver_environment(db),
    );
    // The builtins are left to the analyses that name them.
    ty_module_resolver::file_to_module(db, resolver)
        .is_some_and(|module| standard(model, module).is_some_and(|name| name != "builtins"))
}

#[cfg(test)]
mod tests;
