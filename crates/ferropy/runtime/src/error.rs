use std::{borrow::Cow, error::Error, fmt, result};

/// A Python exception raised by a runtime operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeError(Cow<'static, str>);

impl RuntimeError {
    pub(crate) const ZERO: Self = Self::new("ZeroDivisionError: division by zero");
    pub(crate) const COMPLEX_ZERO: Self = Self::new("ZeroDivisionError: complex division by zero");
    pub(crate) const OVERFLOW: Self = Self::new("OverflowError: result too large for a float");
    pub(crate) const STR_DIGITS: Self = Self::new(
        "ValueError: Exceeds the limit (4300 digits) for integer string conversion; \
         use sys.set_int_max_str_digits() to increase the limit",
    );
    pub(crate) const TYPE: Self = Self::new("TypeError: invalid numeric operand");

    pub(crate) const fn new(message: &'static str) -> Self {
        Self(Cow::Borrowed(message))
    }

    pub(crate) fn owned(message: String) -> Self {
        Self(Cow::Owned(message))
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for RuntimeError {}

/// A value or an exception propagated to the generated entry point.
pub type Result<T> = result::Result<T, RuntimeError>;
