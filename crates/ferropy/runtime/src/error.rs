use std::{borrow::Cow, error::Error, fmt, result};

use crate::{Op, Python};

/// The operand type whose division by zero raised, which selects the message
/// releases before 3.14 report.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Operands {
    Int,
    Float,
    Complex,
}

/// A Python exception raised by a runtime operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeError(Cow<'static, str>);

impl RuntimeError {
    pub(crate) const ZERO: Self = Self::new("ZeroDivisionError: division by zero");
    pub(crate) const OVERFLOW: Self = Self::new("OverflowError: result too large for a float");
    pub(crate) const STR_DIGITS: Self = Self::new(
        "ValueError: Exceeds the limit (4300 digits) for integer string conversion; \
         use sys.set_int_max_str_digits() to increase the limit",
    );
    pub(crate) const TYPE: Self = Self::new("TypeError: invalid numeric operand");

    /// The `ZeroDivisionError` that `op` on `operands` raises on `python`.
    ///
    /// Python 3.14 reports one message for every operator. Earlier releases
    /// name the operation, and 3.13 completed the float modulo message.
    #[cold]
    pub(crate) fn zero_division(op: Op, operands: Operands, python: Python) -> Self {
        if python >= Python::V3_14 {
            return Self::ZERO;
        }
        Self::new(match (operands, op) {
            (Operands::Int, Op::FloorDiv) => {
                "ZeroDivisionError: integer division or modulo by zero"
            }
            (Operands::Int, Op::Mod) => "ZeroDivisionError: integer modulo by zero",
            (Operands::Float, Op::Div) => "ZeroDivisionError: float division by zero",
            (Operands::Float, Op::FloorDiv) => "ZeroDivisionError: float floor division by zero",
            (Operands::Float, Op::Mod) if python >= Python::V3_13 => {
                "ZeroDivisionError: float modulo by zero"
            }
            (Operands::Float, Op::Mod) => "ZeroDivisionError: float modulo",
            (Operands::Complex, _) => "ZeroDivisionError: complex division by zero",
            _ => "ZeroDivisionError: division by zero",
        })
    }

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
