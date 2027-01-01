//! Frontend-independent result and plan types returned by semantic queries to
//! code generation.

use std::collections::BTreeMap;

use crate::dunder::Dunder;
use crate::handles::{
    AliasHandle, AttrHandle, CallHandle, ClassDefHandle, ExceptHandlerHandle, ExprHandle,
    FunctionDefHandle, GeneratorHandle, LambdaHandle, NameHandle, ParamWithDefaultHandle,
};
use crate::library::Function;
use crate::metadata::ClassTable;
use crate::ops::BuiltinOp;
use crate::ops::{HirCmpOp, HirOperator, Side};
use crate::rust_type::RustType;
use crate::span::{Offset, Span};

/// A built-in generic container kind whose type argument codegen queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerKind {
    List,
    Dict,
    Set,
    FrozenSet,
}

/// Failure when resolving a container item or attribute projection.
#[derive(Debug)]
pub enum ProjectionError {
    MissingType(Offset),
    Unsupported { range: Span, construct: String },
}

/// What an annotation admits when its native representation holds other values too.
#[derive(Clone, Debug)]
pub enum Admitted {
    /// A `float`, or a number that stands for one.
    Real,
    /// Instances of these classes.
    Classes(Vec<AdmittedClass>),
}

/// A class entry admitted by an annotation check.
#[derive(Clone, Debug)]
pub enum AdmittedClass {
    Builtin(&'static str),
    DictViews,
    Callable(Vec<usize>),
    Future { task: bool },
    Program(usize),
    Exception(&'static str),
}

/// How a call can pass a built-in method's parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterKind {
    PositionalOnly,
    Positional,
}

/// A parameter that the declaration of a built-in method gives.
#[derive(Debug)]
pub struct Declared {
    pub name: String,
    pub kind: ParameterKind,
    pub default: bool,
}

/// What the declarations of a built-in method say of its arguments.
#[derive(Debug)]
pub struct Taken {
    /// The types of the arguments, by their number.
    pub types: BTreeMap<usize, Vec<RustType>>,
    pub parameters: Vec<Declared>,
}

/// One free name referenced by a nested function, classified for codegen.
#[derive(Debug)]
pub enum ResolvedCapture {
    /// A direct reference to a sibling function in `binder_key`.
    Sibling { binder_key: String, name: String },
    /// A value or cell captured from an enclosing function.
    Direct {
        local: String,
        id: String,
        cell: bool,
        ty: RustType,
    },
}

/// A built-in class or built-in exception class named by an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinClass {
    Builtin(&'static str),
    Exception(&'static str),
}

/// A strict-gate rejection discovered while resolving ordering semantics.
#[derive(Debug)]
pub enum OrderRejection {
    Operation { range: Span, construct: String },
    Planned { range: Span, construct: String },
}

/// A strict-gate rejection discovered while resolving import semantics.
#[derive(Debug)]
pub struct ImportRejection {
    pub range: Span,
    pub construct: String,
}

/// Resolution plan for a single alias in a `from ... import ...` statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportFromAliasPlan {
    pub marker: bool,
    pub type_name: bool,
    pub needs_check: bool,
}

/// What an expression may read besides literals and displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    None,
    /// Reading a name raises at worst and calls no function.
    Names,
    Annotation,
}

/// What a call does to an asynchronous iterator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsyncKind {
    Next,
    Send,
    Throw,
    Close,
}

/// An attribute of every exception, or of every one of a built-in class, that
/// the emitter translates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExceptionAttribute {
    Args,
    Cause,
    Code,
    /// The `value` of a `StopIteration`.
    Value,
    /// Only groups have these, and they can only be read.
    Message,
    Exceptions,
}

impl ExceptionAttribute {
    /// Look up an exception attribute by its Python name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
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

/// Where a class statement runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassScope {
    /// A statement of the module itself.
    Module,
    /// A block of the module, such as an `if`, which may not run.
    Block,
    Class,
    Function,
}

/// What reading a function in a class body as an attribute returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Method,
    Static,
    Class,
    Getter,
    Setter,
    Deleter,
    /// The value that the function's decorators return.
    Decorated,
}

/// How code finds the function that an expression reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionRead {
    /// By the name that its `def` or an import of it binds.
    Direct,
    /// In a variable, a container, an attribute of an object or a class, or the
    /// result of another expression.
    Stored,
    /// By a name that a `def` binds on some paths and an assignment on others.
    Mixed,
}

/// Where an import statement finds a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A type-checking or compiler marker module with no native runtime effects.
    Inert,
    /// A module the program transpiles.
    FirstParty,
    /// The entry module, which Python would run a second time as a new module.
    Entry,
    /// A first-party stub file, which describes a module without its code.
    Stub(String),
    /// A first-party module that does not parse, which the program leaves out.
    Skipped(String),
    /// A standard library module that the runtime provides names of.
    Library(String),
    /// A module outside the source root, such as the standard library.
    External(String),
    /// ty reports the unresolved import.
    Unresolved,
}

/// What a module's namespace binds a name to once the module has run.
#[derive(Clone, Copy, Debug)]
pub enum HirBinding {
    /// A function the program defines, with the module that defines it.
    Function(usize, FunctionDefHandle),
    /// A class the program defines, with the module that defines it.
    Class(usize, ClassDefHandle),
    /// A module whose binding is not proven to have one defined end-of-scope value.
    Block(usize),
    /// A function of the standard library that the runtime provides.
    Library(&'static Function),
    /// A module that an import binds.
    Module,
    /// A name imported from outside the program, such as `typing.cast`.
    External,
    /// No function or class: another value, or nothing.
    Other,
}

/// A user-defined descriptor bound as a class attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "models the five independent Python descriptor protocol hooks on one class"
)]
pub struct Descriptor {
    /// The class whose body binds the descriptor.
    pub owner: usize,
    /// The descriptor's own class.
    pub class: usize,
    /// Whether the descriptor class defines `__get__`.
    pub has_get: bool,
    /// Whether the descriptor class defines `__set__`.
    pub has_set: bool,
    /// Whether the descriptor class defines `__delete__`.
    pub has_delete: bool,
    /// Whether an instance can store its own value that shadows a non-data
    /// descriptor or a data descriptor without `__get__`.
    pub instance: bool,
}

impl Descriptor {
    /// Report whether this is a data descriptor (`__set__` or `__delete__`).
    #[must_use]
    pub fn is_data(self) -> bool {
        self.has_set || self.has_delete
    }
}

/// What an attribute of a class or its instances names (handle-backed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirLookup {
    /// A value that only instances hold.
    Instance,
    /// A value that the body of the class at `owner` assigns, and that an
    /// instance can hide with its own when `instance` is set.
    Value { owner: usize, instance: bool },
    /// A user-defined descriptor bound in the body of `owner`.
    Descriptor(Descriptor),
    /// A function in the body of the class at `owner`, or one without a `def`
    /// that `dataclass` adds to the class.
    Function {
        owner: usize,
        def: Option<FunctionDefHandle>,
        role: Role,
    },
    /// A property that the body of the class at `owner` defines.
    Property { owner: usize },
    /// What the built-in exception with this name defines.
    Exception(&'static str),
    /// Any other binding.
    Other,
}

/// A class member kind stored in [`crate::metadata::ClassMember`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirMemberKind {
    Function(FunctionDefHandle, Role),
    Value(ExprHandle),
    Declaration,
    Other,
}

/// What a dataclass field holds when a call gives it no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataclassDefault {
    Required,
    Value(ExprHandle),
    Factory(ExprHandle),
}

/// A field of a dataclass.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an argument of `field` and independent of the others"
)]
pub struct DataclassField {
    pub name: String,
    /// The class whose body declares the field.
    pub owner: usize,
    pub target: NameHandle,
    pub annotation: ExprHandle,
    pub default: DataclassDefault,
    pub keyword_only: bool,
    /// Whether `__init__` takes the field as a parameter.
    pub init: bool,
    /// Whether only `__init__` and `__post_init__` see the field.
    pub init_only: bool,
    /// Whether `__repr__` shows the field.
    pub repr: bool,
    /// Whether comparisons read the field.
    pub compare: bool,
    /// Whether `__hash__` reads the field.
    pub hash: bool,
    pub call: Option<CallHandle>,
}

/// Where the value of an enum member comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnumGiven {
    Expr(ExprHandle),
    Auto(usize),
}

/// A member or alias of an `enum.Enum` class.
#[derive(Clone, Debug)]
pub struct EnumVariant {
    pub name: String,
    pub target: NameHandle,
    pub value: EnumGiven,
    pub alias: Option<usize>,
}

/// How an expression gives an iterable (handle-backed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IterForm {
    Range(CallHandle),
    View(ExprHandle, String),
    Members(ExprHandle),
    Generator(GeneratorHandle),
    Value,
}

/// How an evaluated iterable starts a pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IterKind {
    Range,
    View(String),
    Items,
    Typed(RustType, Span),
}

impl IterKind {
    /// Report whether this iteration walks a dictionary's `.items()` view.
    #[must_use]
    pub fn is_dict_items(&self) -> bool {
        matches!(self, Self::View(method) if method == "items")
    }
}

/// An operation that calls methods of its operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperatorOperation {
    Binary(HirOperator),
    Augmented(HirOperator),
    Ordering(HirCmpOp),
}

/// One method that a binary or ordering operator tries on an operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatorAttempt {
    pub side: Side,
    pub dunder: Dunder,
    pub owner: usize,
    pub def: Option<FunctionDefHandle>,
    pub concrete: usize,
    pub other: Option<usize>,
    pub defers: bool,
}

impl OperatorOperation {
    /// The methods that objects of the classes `left` and `right` have for the
    /// operation, whatever the earlier ones return: the side, the class of the
    /// object and the method.
    pub fn candidates(
        self,
        classes: &ClassTable,
        left: Option<usize>,
        right: Option<usize>,
    ) -> impl Iterator<Item = (Side, usize, Dunder)> {
        let (forward, reflected) = match self {
            Self::Binary(op) | Self::Augmented(op) => {
                (Some(op.dunder()), Some(op.reflected_dunder()))
            }
            Self::Ordering(op) => op.ordering_dunders().unzip(),
        };
        let in_place = match self {
            Self::Augmented(op) => Some(op.in_place_dunder()),
            Self::Binary(_) | Self::Ordering(_) => None,
        };
        [
            (Side::Left, left, in_place),
            (Side::Left, left, forward),
            (Side::Right, right, reflected),
        ]
        .into_iter()
        .filter_map(|(side, class, dunder)| {
            let (class, dunder) = class.zip(dunder)?;
            classes.defined(class, dunder)?;
            Some((side, class, dunder))
        })
    }

    /// The operation that `CPython` itself performs on operands of the types
    /// `left` and `right`, or `None` when it has none for them.
    #[must_use]
    pub fn builtin(
        self,
        classes: &ClassTable,
        left: RustType,
        right: RustType,
    ) -> Option<BuiltinOp> {
        use crate::ops::{
            BuiltinOp as Builtin,
            HirOperator::{Add, BitAnd, BitOr, BitXor, LShift, Mult, RShift, Sub},
        };
        let (op, in_place) = match self {
            Self::Binary(op) => (op, false),
            Self::Augmented(op) => (op, true),
            Self::Ordering(_) => return None,
        };
        let number = |ty| matches!(ty, RustType::Bool | RustType::Int | RustType::Number);
        let counts = |ty| {
            number(ty)
                || matches!(ty, RustType::Object(class)
                    if classes.defined(class.index, Dunder::Index).is_some())
        };
        Some(match (op, left, right) {
            (Add, RustType::List, _) if in_place => Builtin::ExtendList,
            (Mult, RustType::List, count) if in_place && counts(count) => Builtin::RepeatList,
            (BitOr, RustType::Dict, _) if in_place => Builtin::UpdateDict,
            (BitOr, RustType::Dict, RustType::Dict) => Builtin::MergeDicts,
            (BitOr | BitAnd | BitXor | Sub, set, other) if set.is_set() && other.is_set() => {
                if in_place && set == RustType::Set {
                    Builtin::UpdateSet(op)
                } else {
                    Builtin::CombineSets(op)
                }
            }
            (BitOr | BitAnd | BitXor | Sub, RustType::DictView, _) if !in_place => {
                Builtin::CombineDictView(op, Side::Left)
            }
            (BitOr | BitAnd | BitXor | Sub, _, RustType::DictView) if !in_place => {
                Builtin::CombineDictView(op, Side::Right)
            }
            (Add, _, _) if left == right && left.is_sequence() => Builtin::Concatenate,
            (Mult, sequence, count) if sequence.is_sequence() && counts(count) => {
                Builtin::Repeat(Side::Right)
            }
            (Mult, count, sequence) if counts(count) && sequence.is_sequence() => {
                Builtin::Repeat(Side::Left)
            }
            (BitOr | BitAnd | BitXor | LShift | RShift, _, _) if number(left) && number(right) => {
                Builtin::Bitwise(op)
            }
            _ if op.is_arithmetic() && left.is_numeric() && right.is_numeric() => {
                Builtin::Arithmetic(op)
            }
            _ => return None,
        })
    }
}

/// Pure, `'static` description of the element types an ordering query inspects.
#[derive(Clone, Debug)]
pub enum OrderSource {
    Exprs(Vec<ExprHandle>),
    ListExpr(ExprHandle),
    CallResult(CallHandle),
    Iterable {
        call: CallHandle,
        iterable: ExprHandle,
        name: String,
        keyed: bool,
        kind: IterKind,
    },
    /// Drop key-only types (for `dict.items()` passed to a `key` function, which receives tuples).
    Unknown,
}

/// Context passed to every frontend semantic query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryContext {
    pub module: usize,
    pub class: Option<usize>,
    pub defining: Option<usize>,
}

/// Any syntax node whose inferred Python type codegen can query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypedNode {
    Expr(ExprHandle),
    Name(NameHandle),
    Attr(AttrHandle),
    Call(CallHandle),
    Lambda(LambdaHandle),
    FunctionDef(FunctionDefHandle),
    ParamWithDefault(ParamWithDefaultHandle),
    Alias(AliasHandle),
    ExceptHandler(ExceptHandlerHandle),
}

impl From<ExprHandle> for TypedNode {
    fn from(h: ExprHandle) -> Self {
        Self::Expr(h)
    }
}
impl From<NameHandle> for TypedNode {
    fn from(h: NameHandle) -> Self {
        Self::Name(h)
    }
}
impl From<AttrHandle> for TypedNode {
    fn from(h: AttrHandle) -> Self {
        Self::Attr(h)
    }
}
impl From<CallHandle> for TypedNode {
    fn from(h: CallHandle) -> Self {
        Self::Call(h)
    }
}
impl From<LambdaHandle> for TypedNode {
    fn from(h: LambdaHandle) -> Self {
        Self::Lambda(h)
    }
}
impl From<FunctionDefHandle> for TypedNode {
    fn from(h: FunctionDefHandle) -> Self {
        Self::FunctionDef(h)
    }
}
impl From<ParamWithDefaultHandle> for TypedNode {
    fn from(h: ParamWithDefaultHandle) -> Self {
        Self::ParamWithDefault(h)
    }
}
impl From<AliasHandle> for TypedNode {
    fn from(h: AliasHandle) -> Self {
        Self::Alias(h)
    }
}
impl From<ExceptHandlerHandle> for TypedNode {
    fn from(h: ExceptHandlerHandle) -> Self {
        Self::ExceptHandler(h)
    }
}

/// Independent diagnostic probe candidate inside a rejected statement.
#[derive(Clone, Debug)]
pub struct HirProbeCandidate {
    pub expr: ExprHandle,
    pub condition: bool,
    pub poisoned: Vec<String>,
}

/// The type that holds any argument an annotation admits, such as a `bool`
/// for `int`.
#[must_use]
pub fn iter_boundary(ty: RustType) -> RustType {
    match ty {
        RustType::Int => RustType::Number,
        RustType::Optional(inner) => iter_boundary(*inner).optional(),
        other => other,
    }
}

/// The storage type for a projected container element.
#[must_use]
pub fn proj_storage(ty: RustType) -> RustType {
    match ty {
        RustType::Optional(inner) => proj_storage(*inner).optional(),
        ty if ty.is_numeric() => RustType::Number,
        other => other,
    }
}

/// Report whether a read as `inferred` takes every value of type `available`.
#[must_use]
pub fn proj_covers(inferred: RustType, available: RustType) -> bool {
    let inferred_storage = proj_storage(inferred);
    // Every value that ty lets an item hold is one an iterable takes.
    inferred == RustType::Iterable
        || inferred_storage.join(proj_storage(available)) == inferred_storage
}
