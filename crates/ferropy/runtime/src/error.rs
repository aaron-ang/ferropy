use std::{error::Error, fmt, result};

use crate::{PyInt, Value};

/// The class of a built-in Python exception.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    missing_docs,
    reason = "each variant is named after its Python exception"
)]
pub enum ExceptionKind {
    ArithmeticError,
    AssertionError,
    AttributeError,
    BaseException,
    BlockingIOError,
    BrokenPipeError,
    BufferError,
    BytesWarning,
    ChildProcessError,
    ConnectionAbortedError,
    ConnectionError,
    ConnectionRefusedError,
    ConnectionResetError,
    DeprecationWarning,
    EOFError,
    EncodingWarning,
    Exception,
    FileExistsError,
    FileNotFoundError,
    FloatingPointError,
    FutureWarning,
    GeneratorExit,
    ImportCycleError,
    ImportError,
    ImportWarning,
    IndentationError,
    IndexError,
    InterruptedError,
    IsADirectoryError,
    KeyError,
    LookupError,
    MemoryError,
    ModuleNotFoundError,
    NameError,
    NotADirectoryError,
    NotImplementedError,
    OSError,
    OverflowError,
    PendingDeprecationWarning,
    PermissionError,
    ProcessLookupError,
    PythonFinalizationError,
    RecursionError,
    ReferenceError,
    ResourceWarning,
    RuntimeError,
    RuntimeWarning,
    StopAsyncIteration,
    SyntaxError,
    SyntaxWarning,
    SystemError,
    SystemExit,
    TabError,
    TimeoutError,
    TypeError,
    UnboundLocalError,
    UnicodeDecodeError,
    UnicodeEncodeError,
    UnicodeError,
    UnicodeWarning,
    UserWarning,
    ValueError,
    Warning,
    ZeroDivisionError,
}

impl ExceptionKind {
    /// Report whether this class is `class` or derives from it, as an
    /// `except` clause for `class` catches it.
    #[must_use]
    pub fn is(self, class: Self) -> bool {
        let mut kind = Some(self);
        while let Some(current) = kind {
            if current == class {
                return true;
            }
            kind = current.base();
        }
        false
    }

    fn base(self) -> Option<Self> {
        Some(match self {
            Self::BaseException => return None,
            Self::Exception | Self::GeneratorExit | Self::SystemExit => Self::BaseException,
            Self::FloatingPointError | Self::OverflowError | Self::ZeroDivisionError => {
                Self::ArithmeticError
            }
            Self::BrokenPipeError
            | Self::ConnectionAbortedError
            | Self::ConnectionRefusedError
            | Self::ConnectionResetError => Self::ConnectionError,
            Self::ImportCycleError | Self::ModuleNotFoundError => Self::ImportError,
            Self::IndexError | Self::KeyError => Self::LookupError,
            Self::UnboundLocalError => Self::NameError,
            Self::BlockingIOError
            | Self::ChildProcessError
            | Self::ConnectionError
            | Self::FileExistsError
            | Self::FileNotFoundError
            | Self::InterruptedError
            | Self::IsADirectoryError
            | Self::NotADirectoryError
            | Self::PermissionError
            | Self::ProcessLookupError
            | Self::TimeoutError => Self::OSError,
            Self::NotImplementedError | Self::PythonFinalizationError | Self::RecursionError => {
                Self::RuntimeError
            }
            Self::IndentationError => Self::SyntaxError,
            Self::TabError => Self::IndentationError,
            Self::UnicodeError => Self::ValueError,
            Self::UnicodeDecodeError | Self::UnicodeEncodeError => Self::UnicodeError,
            Self::BytesWarning
            | Self::DeprecationWarning
            | Self::EncodingWarning
            | Self::FutureWarning
            | Self::ImportWarning
            | Self::PendingDeprecationWarning
            | Self::ResourceWarning
            | Self::RuntimeWarning
            | Self::SyntaxWarning
            | Self::UnicodeWarning
            | Self::UserWarning => Self::Warning,
            Self::ArithmeticError
            | Self::AssertionError
            | Self::AttributeError
            | Self::BufferError
            | Self::EOFError
            | Self::ImportError
            | Self::LookupError
            | Self::MemoryError
            | Self::NameError
            | Self::OSError
            | Self::ReferenceError
            | Self::RuntimeError
            | Self::StopAsyncIteration
            | Self::SyntaxError
            | Self::SystemError
            | Self::TypeError
            | Self::ValueError
            | Self::Warning => Self::Exception,
        })
    }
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
    // A `SystemExit` whose argument is a status rather than a message.
    Exit(i32, Box<str>),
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

    /// The exception that calling the class `kind` with `argument` makes.
    ///
    /// It keeps the argument's text, so the argument must be immutable.
    #[must_use]
    pub fn raised(kind: ExceptionKind, argument: Option<Value>) -> Self {
        let status = match (kind, &argument) {
            (ExceptionKind::SystemExit, None | Some(Value::None)) => Some(0),
            (ExceptionKind::SystemExit, Some(Value::Bool(flag))) => Some(i32::from(*flag)),
            (ExceptionKind::SystemExit, Some(Value::Int(status))) => Some(exit_status(status)),
            _ => None,
        };
        let text = match argument {
            None => Ok(String::new()),
            Some(argument) if kind == ExceptionKind::KeyError => argument.repr(),
            Some(Value::Str(text)) => Ok(text),
            Some(argument) => argument.to_str(),
        };
        // An integer can have too many digits to print. The exception is
        // raised all the same, and CPython reports it with this text.
        let text = text
            .unwrap_or_else(|_| "<exception str() failed>".to_owned())
            .into_boxed_str();
        Self(match status {
            Some(status) => Repr::Exit(status, text),
            None => Repr::Owned(kind, text),
        })
    }

    /// The status that an uncaught exception ends the program with, and the
    /// line it prints first, if any.
    pub(crate) fn ending(&self) -> (i32, Option<String>) {
        match &self.0 {
            Repr::Exit(status, _) => (*status, None),
            Repr::Owned(ExceptionKind::SystemExit, message) => (1, Some(message.to_string())),
            _ => (1, Some(self.to_string())),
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
            Repr::Exit(..) => ExceptionKind::SystemExit,
        }
    }

    /// The exception's message, without its class.
    #[must_use]
    pub fn message(&self) -> &str {
        match &self.0 {
            Repr::Static(_, message) => message,
            Repr::Owned(_, message) | Repr::Exit(_, message) => message,
        }
    }
}

// CPython converts the status to a C `long`, which is -1 for an integer that
// does not fit, and then truncates it to a C `int`. Windows has 32-bit longs.
#[expect(clippy::cast_possible_truncation, reason = "as CPython does")]
fn exit_status(status: &PyInt) -> i32 {
    match status.small() {
        Some(status) if cfg!(windows) => i32::try_from(status).unwrap_or(-1),
        Some(status) => status as i32,
        None => -1,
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

/// How control leaves the clauses that a `finally` clause follows.
#[derive(Debug)]
pub enum Exit<T> {
    /// An exception.
    Raise(Exception),
    /// The function returns a value.
    Return(T),
    /// The enclosing loop ends.
    Break,
    /// The enclosing loop goes on with its next iteration.
    Continue,
}

/// A value or an exception propagated to the generated entry point.
pub type Result<T> = result::Result<T, Exception>;

#[cfg(test)]
mod tests;
