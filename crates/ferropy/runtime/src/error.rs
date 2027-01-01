use std::{collections::HashSet, error, fmt, ops::Range, ptr, result};

use num_bigint::BigInt;

use crate::{
    AnyObject, Attribute, Description, Handle, Instance, Object, PyInt, PyTuple, Value,
    function::Passed, strings,
};

// The module of an exception, which is `builtins` unless its class names another.
macro_rules! module {
    () => {
        "builtins"
    };
    ($module:literal) => {
        $module
    };
}

macro_rules! kinds {
    ($($kind:ident $(in $module:literal)?: $($base:ident)*;)+) => {
        /// The class of an exception that Python or `asyncio` raises.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[allow(
            missing_docs,
            reason = "each variant is named after its Python exception"
        )]
        pub enum ExceptionKind {
            $($kind,)+
        }

        impl ExceptionKind {
            const ALL: &[Self] = &[$(Self::$kind),+];

            // The exception whose class `class` is, unless it is a class of
            // the program.
            pub(crate) fn named(class: &'static Description) -> Option<Self> {
                Self::ALL.iter().copied().find(|kind| ptr::eq(kind.class(), class))
            }

            /// The class's description, which a class that derives from it
            /// lists among its bases.
            #[must_use]
            pub const fn class(self) -> &'static Description {
                match self {
                    $(Self::$kind => {
                        static CLASS: Description = Description {
                            name: stringify!($kind),
                            module: module!($($module)?),
                            bases: &[$(ExceptionKind::$base.class()),*],
                            construct: None,
                            members: None,
                            ..Description::PLAIN
                        };
                        &CLASS
                    })+
                }
            }
        }
    };
}

// Each class with the rest of its method resolution order.
kinds! {
    ArithmeticError: Exception BaseException;
    AssertionError: Exception BaseException;
    AttributeError: Exception BaseException;
    BaseException:;
    BaseExceptionGroup: BaseException;
    BlockingIOError: OSError Exception BaseException;
    BrokenPipeError: ConnectionError OSError Exception BaseException;
    BufferError: Exception BaseException;
    BytesWarning: Warning Exception BaseException;
    CancelledError in "asyncio.exceptions": BaseException;
    ChildProcessError: OSError Exception BaseException;
    ConnectionAbortedError: ConnectionError OSError Exception BaseException;
    ConnectionError: OSError Exception BaseException;
    ConnectionRefusedError: ConnectionError OSError Exception BaseException;
    ConnectionResetError: ConnectionError OSError Exception BaseException;
    DeprecationWarning: Warning Exception BaseException;
    EOFError: Exception BaseException;
    EncodingWarning: Warning Exception BaseException;
    Exception: BaseException;
    ExceptionGroup: BaseExceptionGroup Exception BaseException;
    FileExistsError: OSError Exception BaseException;
    FileNotFoundError: OSError Exception BaseException;
    FloatingPointError: ArithmeticError Exception BaseException;
    FutureWarning: Warning Exception BaseException;
    GeneratorExit: BaseException;
    ImportCycleError: ImportError Exception BaseException;
    ImportError: Exception BaseException;
    ImportWarning: Warning Exception BaseException;
    IndentationError: SyntaxError Exception BaseException;
    IndexError: LookupError Exception BaseException;
    InterruptedError: OSError Exception BaseException;
    InvalidStateError in "asyncio.exceptions": Exception BaseException;
    IsADirectoryError: OSError Exception BaseException;
    KeyError: LookupError Exception BaseException;
    LookupError: Exception BaseException;
    MemoryError: Exception BaseException;
    ModuleNotFoundError: ImportError Exception BaseException;
    NameError: Exception BaseException;
    NotADirectoryError: OSError Exception BaseException;
    NotImplementedError: RuntimeError Exception BaseException;
    OSError: Exception BaseException;
    OverflowError: ArithmeticError Exception BaseException;
    PendingDeprecationWarning: Warning Exception BaseException;
    PermissionError: OSError Exception BaseException;
    ProcessLookupError: OSError Exception BaseException;
    PythonFinalizationError: RuntimeError Exception BaseException;
    RecursionError: RuntimeError Exception BaseException;
    ReferenceError: Exception BaseException;
    ResourceWarning: Warning Exception BaseException;
    RuntimeError: Exception BaseException;
    RuntimeWarning: Warning Exception BaseException;
    StopAsyncIteration: Exception BaseException;
    StopIteration: Exception BaseException;
    SyntaxError: Exception BaseException;
    SyntaxWarning: Warning Exception BaseException;
    SystemError: Exception BaseException;
    SystemExit: BaseException;
    TabError: IndentationError SyntaxError Exception BaseException;
    TimeoutError: OSError Exception BaseException;
    TypeError: Exception BaseException;
    UnboundLocalError: NameError Exception BaseException;
    UnicodeDecodeError: UnicodeError ValueError Exception BaseException;
    UnicodeEncodeError: UnicodeError ValueError Exception BaseException;
    UnicodeError: ValueError Exception BaseException;
    UnicodeWarning: Warning Exception BaseException;
    UserWarning: Warning Exception BaseException;
    ValueError: Exception BaseException;
    Warning: Exception BaseException;
    ZeroDivisionError: ArithmeticError Exception BaseException;
}

impl ExceptionKind {
    /// Report whether this class is `class` or derives from it, as an
    /// `except` clause for `class` catches it.
    #[must_use]
    pub fn is(self, class: Self) -> bool {
        self.class().inherits(class.class())
    }

    /// The arguments that a call of the class `name`, which takes those of
    /// this class, passes through a value.
    ///
    /// # Errors
    ///
    /// Raises a type error for keyword arguments that the class does not take
    /// and for the wrong number of arguments. Raises `NotImplementedError`
    /// for arguments that the class keeps in attributes the runtime lacks,
    /// which the transpiler rejects where it knows the class.
    pub fn arguments(self, name: &str, arguments: &Passed<'_>) -> Result<Vec<Value>> {
        let known: &[&str] = match self {
            _ if self.is(Self::ImportError) => &["name", "path"],
            _ if self.is(Self::NameError) => &["name"],
            Self::AttributeError => &["name", "obj"],
            _ => &[],
        };
        if let Some(keyword) = arguments.names().first() {
            return Err(
                if arguments.names().iter().all(|name| known.contains(name)) {
                    raise!(
                        NotImplementedError,
                        "creating `{name}` with the keyword argument '{keyword}'"
                    )
                } else {
                    raise!(TypeError, "{name}() got an unexpected keyword argument")
                },
            );
        }
        let values = arguments.positional();
        if matches!(self, Self::UnicodeDecodeError | Self::UnicodeEncodeError) {
            return Err(if values.len() == 5 {
                raise!(NotImplementedError, "creating `{name}`")
            } else {
                raise!(
                    TypeError,
                    "{name}() takes 5 arguments, not {}",
                    values.len()
                )
            });
        }
        let detailed = self.is(Self::OSError) || self.is(Self::SyntaxError);
        if detailed && values.len() > 1 {
            return Err(raise!(
                NotImplementedError,
                "creating `{name}` with several arguments"
            ));
        }
        Ok(values)
    }

    // The first of `class` and its bases that is built in.
    fn of(class: &'static Description) -> Self {
        let kind = |class: &Description| {
            let mut kinds = Self::ALL.iter();
            kinds.find(|kind| ptr::eq(kind.class(), class)).copied()
        };
        kind(class)
            .or_else(|| class.bases.iter().find_map(|base| kind(base)))
            .unwrap_or(Self::BaseException)
    }
}

impl fmt::Display for ExceptionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// A raised Python exception.
#[derive(Debug, Clone)]
pub struct Exception(Repr);

// An exception that nothing has named has no identity and no attributes that
// its class and arguments do not decide, so one with at most a string as its
// argument needs no object.
//
// The kind sits beside the variant tag rather than in an outer struct, so
// `Result<()>` stays as small as the message alone.
#[derive(Debug, Clone)]
enum Repr {
    Bare(ExceptionKind),
    Static(ExceptionKind, &'static str),
    Owned(ExceptionKind, Box<str>),
    Object(AnyObject),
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
    // The object of a program's exception, which holds its own methods.
    pub(crate) fn held_object(&self) -> Option<&AnyObject> {
        match &self.0 {
            Repr::Object(object) => Some(object),
            _ => None,
        }
    }

    pub(crate) const ZERO: Self = Self::new(ExceptionKind::ZeroDivisionError, "division by zero");
    pub(crate) const OVERFLOW: Self =
        Self::new(ExceptionKind::OverflowError, "result too large for a float");
    pub(crate) const STR_DIGITS: Self = Self::new(
        ExceptionKind::ValueError,
        "Exceeds the limit (4300 digits) for integer string conversion; \
         use sys.set_int_max_str_digits() to increase the limit",
    );
    pub(crate) const TYPE: Self = Self::new(ExceptionKind::TypeError, "invalid numeric operand");

    /// What code raises where a type checker proves that it never runs. Only a
    /// value that does not match its annotation, which an unchecked call can
    /// pass, leads there.
    pub const MISMATCH: Self = Self::new(
        ExceptionKind::TypeError,
        "a value does not match its annotation",
    );

    pub(crate) const fn new(kind: ExceptionKind, message: &'static str) -> Self {
        Self(if message.is_empty() {
            Repr::Bare(kind)
        } else {
            Repr::Static(kind, message)
        })
    }

    #[inline]
    pub(crate) fn from_args(kind: ExceptionKind, message: fmt::Arguments<'_>) -> Self {
        match message.as_str() {
            Some(message) => Self::new(kind, message),
            None => Self(Repr::Owned(kind, message.to_string().into())),
        }
    }

    /// The exception that calling the class `kind` with `arguments` makes.
    #[must_use]
    pub fn raised(kind: ExceptionKind, arguments: impl IntoIterator<Item = Value>) -> Self {
        let mut arguments = arguments.into_iter();
        Self(match (arguments.next(), arguments.next()) {
            (None, _) => Repr::Bare(kind),
            (Some(Value::Str(text)), None) => Repr::Owned(kind, text.into()),
            (first, second) => {
                let arguments = first.into_iter().chain(second).chain(arguments);
                Repr::Object(object(kind, arguments.collect()))
            }
        })
    }

    // The exception that calling the class `kind` through a value makes.
    pub(crate) fn called(kind: ExceptionKind, name: &str, arguments: &Passed<'_>) -> Result<Self> {
        let values = kind.arguments(name, arguments)?;
        if kind.is(ExceptionKind::BaseExceptionGroup) {
            return Self::group(kind, values);
        }
        Ok(Self::raised(kind, values))
    }

    // The error that converting `subject` with the codec `encoding` raises.
    // `action` says what the codec cannot do with the items in `range`.
    pub(crate) fn unicode(
        kind: ExceptionKind,
        encoding: &str,
        subject: Value,
        range: Range<usize>,
        reason: &str,
        action: &str,
    ) -> Self {
        let position = |position: usize| Value::Int(BigInt::from(position).into());
        let object = object(
            kind,
            vec![
                encoding.to_owned().into(),
                subject,
                position(range.start),
                position(range.end),
                reason.to_owned().into(),
            ],
        );
        if let Some(state) = object.raisable() {
            let text = format!("'{encoding}' codec can't {action}: {reason}");
            state.kept.set(text.into());
        }
        Self(Repr::Object(object))
    }

    /// The same exception as an object, so that every handle to it names one
    /// object.
    #[must_use]
    pub fn shared(self) -> Self {
        Self(Repr::Object(self.into_object()))
    }

    fn into_object(self) -> AnyObject {
        let (kind, arguments) = match self.0 {
            Repr::Object(object) => return object,
            Repr::Bare(kind) => (kind, Vec::new()),
            Repr::Static(kind, text) => (kind, vec![Value::Str(text.to_owned())]),
            Repr::Owned(kind, text) => (kind, vec![Value::Str(text.into())]),
        };
        object(kind, arguments)
    }

    /// The same exception with `cause`, as `raise ... from` sets it.
    #[must_use]
    pub fn caused_by(self, cause: Option<Self>) -> Self {
        let object = self.into_object();
        if let Some(state) = object.raisable() {
            state.set_cause(cause);
        }
        Self(Repr::Object(object))
    }

    /// Take the exception as an instance of the class whose handle `T` is.
    ///
    /// # Errors
    /// Raises a type error for an exception of any other class.
    pub fn object<T: Handle>(self) -> Result<T> {
        Value::from(self).object()
    }

    /// What the exception holds.
    ///
    /// # Errors
    /// Raises a type error for an exception without an object, which no name
    /// can refer to.
    pub fn raisable(&self) -> Result<&Raisable> {
        match &self.0 {
            Repr::Object(object) => object.raisable(),
            _ => None,
        }
        .ok_or_else(|| raise!(TypeError, "expected an exception object"))
    }

    /// Report whether both handles name the same object, as `is` does.
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Repr::Object(a), Repr::Object(b)) => a.id() == b.id(),
            _ => false,
        }
    }

    /// The status that an uncaught exception ends the program with, and the
    /// line it prints first, if any.
    pub(crate) fn ending(&self) -> (i32, Option<String>) {
        if !self.is(ExceptionKind::SystemExit) {
            return (1, Some(self.to_string()));
        }
        let code = match &self.0 {
            Repr::Object(object) => object.raisable().and_then(|state| state.kept.found()),
            Repr::Bare(_) => None,
            _ => return (1, Some(self.message())),
        };
        match code {
            None | Some(Value::None) => (0, None),
            Some(Value::Bool(flag)) => (i32::from(flag), None),
            Some(Value::Int(status)) => (exit_status(&status), None),
            Some(code) => (
                1,
                Some(code.to_str().unwrap_or_else(|_| UNPRINTABLE.to_owned())),
            ),
        }
    }

    /// The exception's class.
    #[must_use]
    pub fn class(&self) -> &'static Description {
        match &self.0 {
            Repr::Bare(kind) | Repr::Static(kind, _) | Repr::Owned(kind, _) => kind.class(),
            Repr::Object(object) => object.class(),
        }
    }

    /// The built-in class that the exception's class is, or the first that
    /// it derives from.
    #[must_use]
    pub fn kind(&self) -> ExceptionKind {
        match &self.0 {
            Repr::Bare(kind) | Repr::Static(kind, _) | Repr::Owned(kind, _) => *kind,
            Repr::Object(object) => ExceptionKind::of(object.class()),
        }
    }

    /// Report whether an `except` clause for the built-in class `kind`
    /// catches the exception.
    #[must_use]
    pub fn is(&self, kind: ExceptionKind) -> bool {
        self.inherits(kind.class())
    }

    /// Report whether an `except` clause for `class` catches the exception.
    #[must_use]
    pub fn inherits(&self, class: &'static Description) -> bool {
        self.class().inherits(class)
    }

    /// Format the exception as Python's `str` does.
    ///
    /// # Errors
    /// Raises what formatting its arguments raises.
    pub fn to_str(&self) -> Result<String> {
        match &self.0 {
            Repr::Object(object) => display(object),
            Repr::Bare(kind) if kind.is(ExceptionKind::SyntaxError) => Ok("None".to_owned()),
            Repr::Bare(_) => Ok(String::new()),
            Repr::Static(ExceptionKind::KeyError, text) => Ok(strings::repr(text)),
            Repr::Owned(ExceptionKind::KeyError, text) => Ok(strings::repr(text)),
            Repr::Static(_, text) => Ok((*text).to_owned()),
            Repr::Owned(_, text) => Ok(text.to_string()),
        }
    }

    /// The exception's message, without its class, as an uncaught exception
    /// prints it.
    #[must_use]
    pub fn message(&self) -> String {
        self.to_str().unwrap_or_else(|_| UNPRINTABLE.to_owned())
    }
}

// The text that CPython prints for an exception whose `str` fails, as an
// integer with too many digits makes it do.
const UNPRINTABLE: &str = "<exception str() failed>";

/// What an exception object holds besides the attributes that its class
/// declares.
#[derive(Debug, Default)]
pub struct Raisable {
    args: Attribute<PyTuple>,
    cause: Attribute<Exception>,
    // What the `__init__` of a built-in class keeps beside `args`: the
    // `code` of a `SystemExit`, the `value` of a `StopIteration` and the `msg`
    // of a `SyntaxError` or an `ImportError`. For an error of a codec, its text.
    kept: Attribute<Value>,
}

impl Raisable {
    /// Read `args`.
    #[must_use]
    pub fn args(&self) -> PyTuple {
        self.args
            .found()
            .unwrap_or_else(|| PyTuple::new(Vec::new()))
    }

    /// Assign `args`.
    pub fn set_args(&self, args: PyTuple) {
        self.args.set(args);
    }

    /// Read `__cause__`.
    #[must_use]
    pub fn cause(&self) -> Option<Exception> {
        self.cause.found()
    }

    /// Assign `__cause__`.
    pub fn set_cause(&self, cause: Option<Exception>) {
        self.cause.replace(cause.map(Exception::shared));
    }

    /// Read the `code` of a `SystemExit` or the `value` of a `StopIteration`.
    #[must_use]
    pub fn kept(&self) -> Value {
        self.kept.found().unwrap_or(Value::None)
    }

    /// Assign the `code` of a `SystemExit` or the `value` of a `StopIteration`.
    pub fn set_kept(&self, value: Value) {
        self.kept.set(value);
    }

    /// Run the `__init__` that `class` defines or inherits from a built-in
    /// class.
    pub fn initialize(&self, class: ExceptionKind, arguments: Vec<Value>) {
        let args = PyTuple::new(arguments);
        self.args.set(args.clone());
        let kept = match (initializer(class.class()), args.values()) {
            (Some(Keeps::Code), []) => return,
            (Some(Keeps::Code | Keeps::Text), [only]) => Some(only.clone()),
            (Some(Keeps::Code), _) => Some(args.into()),
            (Some(Keeps::First), [first, ..]) => Some(first.clone()),
            (Some(Keeps::Text), _) => None,
            _ => return,
        };
        self.kept.replace(kept);
    }

    /// Move everything that could hold other objects to `values`, as
    /// [`Instance::release`] does.
    pub fn release(&self, values: &mut Vec<Value>) {
        self.cause.release(values);
        self.args.release(values);
        self.kept.release(values);
    }
}

// How the `__init__` of a built-in class keeps its arguments beside `args`.
#[derive(Clone, Copy)]
enum Keeps {
    // `SystemExit` keeps the arguments as its `code`.
    Code,
    // `SyntaxError` keeps the first argument as its `msg`, and `StopIteration`
    // as its `value`.
    First,
    // `ImportError` keeps a single argument as its `msg`.
    Text,
}

// What the first `__init__` that `class` inherits from a built-in class
// keeps.
fn initializer(class: &'static Description) -> Option<Keeps> {
    [class].iter().chain(class.bases).find_map(|class| {
        let is = |kind: ExceptionKind| ptr::eq(*class, kind.class());
        Some(if is(ExceptionKind::SystemExit) {
            Keeps::Code
        } else if is(ExceptionKind::SyntaxError) || is(ExceptionKind::StopIteration) {
            Keeps::First
        } else if is(ExceptionKind::ImportError) {
            Keeps::Text
        } else {
            return None;
        })
    })
}

// An instance of a built-in class.
struct Builtin {
    kind: ExceptionKind,
    raisable: Raisable,
}

impl Instance for Builtin {
    const CLASS: &'static Description = ExceptionKind::BaseException.class();

    fn class(&self) -> &'static Description {
        self.kind.class()
    }

    fn raisable(&self) -> Option<&Raisable> {
        Some(&self.raisable)
    }

    fn release(&self, values: &mut Vec<Value>) {
        self.raisable.release(values);
    }
}

fn object(kind: ExceptionKind, arguments: Vec<Value>) -> AnyObject {
    let raisable = Raisable::default();
    raisable.initialize(kind, arguments);
    AnyObject::new(Builtin { kind, raisable })
}

/// Format an object as Python's `str` does.
pub(crate) fn display(object: &AnyObject) -> Result<String> {
    match object.own_str()? {
        Some(text) => Ok(text),
        None => inherited(object),
    }
}

// Format an object as the first `__str__` that its class inherits from a
// built-in class does.
pub(crate) fn inherited(object: &AnyObject) -> Result<String> {
    let mut object = object.clone();
    let mut seen = HashSet::new();
    loop {
        let Some(state) = object.raisable() else {
            return Value::Object(object).repr();
        };
        // An exception can be its own argument.
        if !seen.insert(object.id()) {
            return Err(raise!(RecursionError, "maximum recursion depth exceeded"));
        }
        if let Some(group) = Group::of(&object) {
            return Ok(group.summary());
        }
        let shown = match (formatter(object.class()), state.args().values()) {
            (
                Some(
                    ExceptionKind::SyntaxError
                    | ExceptionKind::UnicodeDecodeError
                    | ExceptionKind::UnicodeEncodeError,
                ),
                _,
            ) => state.kept(),
            (Some(ExceptionKind::ImportError), _)
                if let Some(text @ Value::Str(_)) = state.kept.found() =>
            {
                text
            }
            (_, []) => return Ok(String::new()),
            (Some(ExceptionKind::KeyError), [key]) => return key.repr(),
            (_, [only]) => only.clone(),
            _ => state.args().into(),
        };
        let Value::Object(next) = shown else {
            return shown.to_str();
        };
        if let Some(text) = next.own_str()? {
            return Ok(text);
        }
        object = next;
    }
}

// The first built-in class with its own `__str__` that `class` is or
// inherits from.
fn formatter(class: &'static Description) -> Option<ExceptionKind> {
    [class].iter().chain(class.bases).find_map(|class| {
        [
            ExceptionKind::ImportError,
            ExceptionKind::KeyError,
            ExceptionKind::OSError,
            ExceptionKind::SyntaxError,
            ExceptionKind::UnicodeDecodeError,
            ExceptionKind::UnicodeEncodeError,
        ]
        .into_iter()
        .find(|kind| ptr::eq(*class, kind.class()))
    })
}

impl From<Exception> for Value {
    fn from(exception: Exception) -> Self {
        Self::Object(exception.into_object())
    }
}

impl<T: Instance> From<Object<T>> for Exception {
    fn from(object: Object<T>) -> Self {
        Self(Repr::Object(object.into()))
    }
}

impl TryFrom<Value> for Exception {
    type Error = Self;

    fn try_from(value: Value) -> Result<Self> {
        match value {
            Value::Object(object) if object.raisable().is_some() => Ok(Self(Repr::Object(object))),
            other => Err(other.mismatch("an exception")),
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

// The last line that CPython prints for an uncaught exception.
fn line(class: &'static Description, message: &str) -> String {
    let mut text = String::new();
    if !matches!(class.module, "builtins" | "__main__") {
        text.push_str(class.module);
        text.push('.');
    }
    text.push_str(class.name);
    if !message.is_empty() {
        text.push_str(": ");
        text.push_str(message);
    }
    text
}

impl fmt::Display for Exception {
    // The line that CPython prints, then the exceptions nested in a group.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&line(self.class(), &self.message()))?;
        if let Repr::Object(object) = &self.0
            && let Some(group) = Group::of(object)
        {
            group.write_nested(f)?;
        }
        Ok(())
    }
}

impl error::Error for Exception {}

/// An exception that left an exported function.
///
/// Unlike an [`Exception`], it holds no Python object, so other threads can
/// use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    class: &'static Description,
    message: Box<str>,
}

impl Error {
    /// The name of the exception's class.
    #[must_use]
    pub fn class_name(&self) -> &'static str {
        self.class.name
    }

    /// The built-in class that the exception's class is, or the first that
    /// it derives from.
    #[must_use]
    pub fn kind(&self) -> ExceptionKind {
        ExceptionKind::of(self.class)
    }

    /// The exception's message, without its class.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl From<Exception> for Error {
    fn from(exception: Exception) -> Self {
        Self {
            class: exception.class(),
            message: exception.message().into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&line(self.class, &self.message))
    }
}

impl error::Error for Error {}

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

mod group;
mod unhandled;

pub(crate) use group::Group;
pub use unhandled::Unhandled;

#[cfg(test)]
mod tests;
