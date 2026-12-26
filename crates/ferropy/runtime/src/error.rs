use std::{error::Error, fmt, result};

/// The class of a Python exception that the runtime raises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    missing_docs,
    reason = "each variant is named after its Python exception"
)]
pub enum ExceptionKind {
    AttributeError,
    BrokenPipeError,
    ImportError,
    IndexError,
    KeyError,
    MemoryError,
    NameError,
    OSError,
    OverflowError,
    RecursionError,
    RuntimeError,
    TypeError,
    ValueError,
    ZeroDivisionError,
}

impl fmt::Display for ExceptionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// A Python exception raised by a runtime operation.
#[derive(Debug, Clone)]
pub struct Exception(Repr);

// The kind sits beside the variant tag rather than in an outer struct, so
// `Result<()>` stays as small as the message alone.
#[derive(Debug, Clone)]
enum Repr {
    Static(ExceptionKind, &'static str),
    Owned(ExceptionKind, Box<str>),
}

/// Build an [`Exception`] of the named kind from a format string. A message
/// without arguments is borrowed rather than allocated.
macro_rules! raise {
    ($kind:ident, $($message:tt)+) => {
        $crate::Exception::from_args(
            $crate::ExceptionKind::$kind,
            format_args!($($message)+),
        )
    };
}

pub(crate) use raise;

impl Exception {
    pub(crate) const ZERO: Self = Self::new(ExceptionKind::ZeroDivisionError, "division by zero");
    pub(crate) const OVERFLOW: Self =
        Self::new(ExceptionKind::OverflowError, "result too large for a float");
    pub(crate) const STR_DIGITS: Self = Self::new(
        ExceptionKind::ValueError,
        "Exceeds the limit (4300 digits) for integer string conversion; \
         use sys.set_int_max_str_digits() to increase the limit",
    );
    pub(crate) const TYPE: Self = Self::new(ExceptionKind::TypeError, "invalid numeric operand");

    pub(crate) const fn new(kind: ExceptionKind, message: &'static str) -> Self {
        Self(Repr::Static(kind, message))
    }

    #[inline]
    pub(crate) fn from_args(kind: ExceptionKind, message: fmt::Arguments<'_>) -> Self {
        match message.as_str() {
            Some(message) => Self::new(kind, message),
            None => Self(Repr::Owned(kind, message.to_string().into())),
        }
    }

    /// A `KeyError` for a missing key, given the key's `repr`.
    pub(crate) fn missing_key(repr: String) -> Self {
        Self(Repr::Owned(ExceptionKind::KeyError, repr.into()))
    }

    /// The exception's class.
    #[must_use]
    pub fn kind(&self) -> ExceptionKind {
        match self.0 {
            Repr::Static(kind, _) | Repr::Owned(kind, _) => kind,
        }
    }

    /// The exception's message, without its class.
    #[must_use]
    pub fn message(&self) -> &str {
        match &self.0 {
            Repr::Static(_, message) => message,
            Repr::Owned(_, message) => message,
        }
    }
}

impl PartialEq for Exception {
    fn eq(&self, other: &Self) -> bool {
        self.kind() == other.kind() && self.message() == other.message()
    }
}

impl Eq for Exception {}

impl fmt::Display for Exception {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.message() {
            "" => write!(f, "{}", self.kind()),
            message => write!(f, "{}: {message}", self.kind()),
        }
    }
}

impl Error for Exception {}

/// A value or an exception propagated to the generated entry point.
pub type Result<T> = result::Result<T, Exception>;

#[cfg(test)]
mod tests;
