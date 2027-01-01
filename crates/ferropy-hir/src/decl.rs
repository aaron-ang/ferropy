//! Frontend-independent declaration vocabulary for lowered Python programs.

use crate::query::Role;
use crate::rust_type::RustType;

/// Execution kind of a lowered function or method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirFunctionKind {
    Sync,
    Async { resists_exit: bool },
    Generator,
    AsyncGenerator,
}

impl HirFunctionKind {
    #[must_use]
    pub fn is_async(self) -> bool {
        matches!(self, Self::Async { .. } | Self::AsyncGenerator)
    }

    #[must_use]
    pub fn yields(self) -> bool {
        matches!(self, Self::Generator | Self::AsyncGenerator)
    }

    #[must_use]
    pub fn coroutine_resists_exit(self) -> Option<bool> {
        match self {
            Self::Async { resists_exit } => Some(resists_exit),
            _ => None,
        }
    }
}

/// How a call can pass a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirParameterKind {
    PositionalOnly,
    Positional,
    KeywordOnly,
    /// `*args`, which holds the other positional arguments.
    Variadic,
    /// `**kwargs`, which holds the other keyword arguments.
    Keywords,
}

impl HirParameterKind {
    #[must_use]
    pub fn is_variadic(self) -> bool {
        matches!(self, Self::Variadic | Self::Keywords)
    }
}

/// Classification of a lowered Python class declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirClassRole {
    Plain,
    Dataclass { frozen: bool, slots: bool },
    Enum,
    Exception,
    Metaclass,
}

/// A compile-time constant literal for a `Final` module global.
#[derive(Clone, Debug, PartialEq)]
pub enum HirLiteral {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
}

/// The key of a function in the body of `class`, whose signature the class's
/// module holds. Each accessor of a property has its own.
#[must_use]
pub fn method_key(class: &str, name: &str, role: Role) -> String {
    match role {
        Role::Setter => format!("{class}.{name}.setter"),
        Role::Deleter => format!("{class}.{name}.deleter"),
        _ => format!("{class}.{name}"),
    }
}

/// The key of a function defined in the function with key `outer`, which no
/// Python name can spell.
#[must_use]
pub fn nested_key(outer: &str, name: &str) -> String {
    format!("{outer}.<locals>.{name}")
}

/// Lower a parameter type that outlives the call (default, generator, coroutine).
#[must_use]
pub fn held_type(ty: RustType) -> RustType {
    match ty {
        RustType::Callable(_) => RustType::Function,
        other => other,
    }
}
