//! Frontend-independent result and plan types returned by semantic queries to
//! code generation.

use std::collections::BTreeMap;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
