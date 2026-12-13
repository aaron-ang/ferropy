use std::{error::Error, fmt, result};

/// A Python exception raised by a scalar operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeError(pub(crate) &'static str);

impl RuntimeError {
    pub(crate) const ZERO: Self = Self("ZeroDivisionError: division by zero");
    pub(crate) const COMPLEX_ZERO: Self = Self("ZeroDivisionError: complex division by zero");
    pub(crate) const OVERFLOW: Self = Self("OverflowError: result too large for a float");
    pub(crate) const STR_DIGITS: Self = Self(
        "ValueError: Exceeds the limit (4300 digits) for integer string conversion; \
         use sys.set_int_max_str_digits() to increase the limit",
    );
    pub(crate) const TYPE: Self = Self("TypeError: invalid numeric operand");
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Error for RuntimeError {}

/// A scalar value or an exception propagated to the generated entry point.
pub type Result<T> = result::Result<T, RuntimeError>;
