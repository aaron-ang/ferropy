use std::{
    cmp::Ordering,
    fmt,
    ops::{BitAnd, BitOr, BitXor},
};

use crate::{
    Complex64, Exception, PyInt, PyTuple, Python, Result, Truth, Value, complex, float, format,
    identity, power, raise,
};

/// A numeric value whose Python kind is only known at runtime.
#[derive(Debug, Clone)]
pub enum PyNumber {
    /// Boolean, including values passed to an integer parameter.
    Bool(bool),
    /// Arbitrary-precision integer.
    Int(PyInt),
    /// Binary64 floating-point number.
    Float(f64),
    /// Complex number with two binary64 components.
    Complex(Complex64),
}

macro_rules! conversion {
    ($type:ty, $variant:ident) => {
        impl From<$type> for PyNumber {
            fn from(value: $type) -> Self {
                Self::$variant(value)
            }
        }
    };
}
conversion!(bool, Bool);
conversion!(PyInt, Int);
conversion!(f64, Float);
conversion!(Complex64, Complex);

/// Python numeric binary operators.
#[derive(Debug, Clone, Copy)]
pub enum Op {
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
    /// True division.
    Div,
    /// Floor division.
    FloorDiv,
    /// Remainder.
    Mod,
    /// Exponentiation.
    Pow,
}

impl fmt::Display for PyNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(b) => f.write_str(if *b { "True" } else { "False" }),
            Self::Int(n) => n.fmt(f),
            Self::Float(n) => f.write_str(&float::display(*n)),
            Self::Complex(z) => complex::display(*z, f),
        }
    }
}

impl PyNumber {
    /// Convert to text as Python's `str` does.
    ///
    /// # Errors
    /// Raises `ValueError` for an integer above Python's digit limit.
    pub fn to_str(&self) -> Result<String> {
        match self {
            Self::Int(n) => n.to_str(),
            other => Ok(other.to_string()),
        }
    }

    /// Format the number as Python's `format(value, spec)` does.
    ///
    /// # Errors
    /// Raises the `ValueError` Python raises for an invalid spec.
    pub fn format(&self, spec: &str, python: Python) -> Result<String> {
        match self {
            Self::Bool(b) => format::boolean(*b, spec, python),
            Self::Int(n) => format::int(n, spec, python),
            Self::Float(f) => format::float(*f, spec, python),
            Self::Complex(z) => format::complex(*z, spec, python),
        }
    }

    /// Apply unary plus, promoting booleans to integers.
    #[must_use]
    pub fn positive(self) -> Self {
        match self {
            Self::Bool(b) => PyInt::from(i64::from(b)).into(),
            other => other,
        }
    }

    /// Apply unary minus, creating a new object as `CPython` does.
    #[must_use]
    pub fn negative(self) -> Self {
        match self {
            Self::Bool(b) => PyInt::from(-i64::from(b)).into(),
            Self::Int(n) => (-n).into(),
            Self::Float(n) => identity::fresh(-n).into(),
            Self::Complex(z) => identity::fresh(-z).into(),
        }
    }

    /// Test truthiness as Python's `bool` does: only zero is false.
    #[must_use]
    pub fn truth(&self) -> bool {
        Truth::truth(self)
    }

    /// Extract a Python index.
    ///
    /// # Errors
    /// Rejects non-integral kinds.
    pub fn integer(self) -> Result<PyInt> {
        match self.positive() {
            Self::Int(n) => Ok(n),
            _ => Err(Exception::TYPE),
        }
    }

    /// Truncate a real value toward zero, as `int` does.
    ///
    /// # Errors
    /// Raises `ValueError` for NaN, `OverflowError` for an infinity, and
    /// `TypeError` for complex values.
    pub fn truncate(&self) -> Result<PyInt> {
        match self {
            Self::Bool(b) => Ok(PyInt::from(i64::from(*b))),
            Self::Int(n) => Ok(n.clone()),
            Self::Float(f) => float::truncate(*f),
            Self::Complex(_) => Err(raise!(
                TypeError,
                "int() argument must be a string, a bytes-like object or a real number, not 'complex'"
            )),
        }
    }

    /// Convert a real value to binary64.
    ///
    /// # Errors
    /// Rejects complex values and oversized integers.
    pub fn float(&self) -> Result<f64> {
        match self {
            Self::Bool(b) => Ok(f64::from(*b)),
            Self::Int(n) => n.float(),
            Self::Float(n) => Ok(*n),
            Self::Complex(_) => Err(Exception::TYPE),
        }
    }

    /// Convert a number to a complex value. A complex argument is returned
    /// unchanged, as `complex(z) is z` holds in `CPython`.
    ///
    /// # Errors
    /// Raises overflow for oversized integers.
    pub fn complex(&self) -> Result<Complex64> {
        match self {
            Self::Complex(z) => Ok(*z),
            _ => Ok(identity::fresh(Complex64::new(self.float()?, 0.0))),
        }
    }

    /// Construct a complex number from two numeric arguments.
    ///
    /// # Errors
    /// Raises overflow for oversized integers.
    pub fn pair(&self, other: &Self) -> Result<Complex64> {
        let a = self.complex()?;
        let b = other.complex()?;
        let re = if matches!(other, Self::Complex(_)) {
            a.re - b.im
        } else {
            a.re
        };
        let im = if matches!(self, Self::Complex(_)) {
            a.im + b.re
        } else {
            b.re
        };
        Ok(identity::fresh(Complex64::new(re, im)))
    }

    /// Real component in its Python numeric kind. A real number is its own
    /// real part.
    #[must_use]
    pub fn real(self) -> Self {
        match self {
            Self::Complex(z) => identity::fresh(z.re).into(),
            other => other.positive(),
        }
    }

    /// Imaginary component in its Python numeric kind.
    #[must_use]
    pub fn imag(self) -> Self {
        match self {
            Self::Complex(z) => identity::fresh(z.im).into(),
            Self::Float(_) => 0.0.into(),
            _ => PyInt::from(0).into(),
        }
    }

    /// Complex conjugate.
    #[must_use]
    pub fn conjugate(self) -> Self {
        match self {
            Self::Complex(z) => identity::fresh(z.conj()).into(),
            other => other.positive(),
        }
    }

    /// Absolute value or complex magnitude, as a new object.
    ///
    /// # Errors
    /// Raises overflow for an unrepresentable finite magnitude.
    pub fn absolute(self) -> Result<Self> {
        match self {
            Self::Complex(z) => {
                let r = z.norm();
                if r.is_infinite() && z.is_finite() {
                    return Err(Exception::OVERFLOW);
                }
                Ok(identity::fresh(r).into())
            }
            Self::Float(n) => Ok(identity::fresh(n.abs()).into()),
            other => {
                let n = other.integer()?;
                Ok(if n < 0.into() { -n } else { n }.into())
            }
        }
    }

    /// Round to nearest with ties to even.
    ///
    /// # Errors
    /// Rejects complex values, invalid integer conversions and overflow.
    pub fn round(self, digits: Option<PyInt>) -> Result<Self> {
        match self {
            Self::Float(n) => float::round(n, digits).map(identity::fresh),
            other => Ok(float::round_integer(other.integer()?, digits).into()),
        }
    }

    /// Return `(quotient, remainder)` as Python's `divmod` does.
    ///
    /// # Errors
    /// Raises `TypeError` for complex operands and `ZeroDivisionError` for a
    /// zero divisor.
    pub fn divmod(self, other: Self) -> Result<PyTuple> {
        if matches!(self, Self::Complex(_)) || matches!(other, Self::Complex(_)) {
            return Err(raise!(
                TypeError,
                "unsupported operand type(s) for divmod()"
            ));
        }
        if matches!(self, Self::Float(_)) || matches!(other, Self::Float(_)) {
            let (a, b) = (self.float()?, other.float()?);
            if b == 0.0 {
                return Err(Exception::ZERO);
            }
            let (q, r) = float::divmod(a, b);
            return Ok(PyTuple::new(vec![
                Value::Float(identity::fresh(q)),
                Value::Float(identity::fresh(r)),
            ]));
        }
        let (q, r) = self.integer()?.divmod(other.integer()?)?;
        Ok(PyTuple::new(vec![Value::Int(q), Value::Int(r)]))
    }

    /// Raise `self` to `exponent`, optionally modulo `modulus`, as Python's
    /// `pow` does.
    ///
    /// # Errors
    /// Raises `TypeError` when `modulus` is provided with non-integer operands,
    /// `ValueError` for a zero modulus or uninvertible base, or what `**` raises.
    pub fn pow_mod(self, exponent: Self, modulus: Option<Self>, python: Python) -> Result<Self> {
        let Some(modulus) = modulus else {
            return self.binary(Op::Pow, exponent, python);
        };
        if !matches!(self, Self::Bool(_) | Self::Int(_))
            || !matches!(exponent, Self::Bool(_) | Self::Int(_))
            || !matches!(modulus, Self::Bool(_) | Self::Int(_))
        {
            return Err(raise!(
                TypeError,
                "pow() 3rd argument not allowed unless all arguments are integers"
            ));
        }
        Ok(power::int_mod(self.integer()?, exponent.integer()?, modulus.integer()?)?.into())
    }

    /// Apply `op` after both operands are evaluated, with `python`'s promotion
    /// rules. The result is a new object.
    ///
    /// # Errors
    /// Raises zero division, overflow or an invalid operand error.
    #[inline]
    pub fn binary(self, op: Op, other: Self, python: Python) -> Result<Self> {
        match (self, other) {
            // Keep the integer path inline in generated loops. Two integers
            // cannot produce a NaN, so the result needs no identity tag.
            (Self::Int(a), Self::Int(b)) => Self::integers(a, op, b, python),
            (a, b) => a.combine(op, b, python).map(identity::fresh),
        }
    }

    fn combine(self, op: Op, other: Self, python: Python) -> Result<Self> {
        match (&self, &other) {
            (Self::Complex(a), Self::Complex(b)) => {
                return Ok(complex::binary(op, *a, *b, python)?.into());
            }
            (Self::Complex(z), real) => {
                return Ok(complex::mixed(op, *z, real.float()?, false, python)?.into());
            }
            (real, Self::Complex(z)) => {
                return Ok(complex::mixed(op, *z, real.float()?, true, python)?.into());
            }
            _ => {}
        }
        if matches!(self, Self::Float(_)) || matches!(other, Self::Float(_)) {
            let (a, b) = (self.float()?, other.float()?);
            return Ok(match op {
                Op::Pow => return power::float(a, b, python),
                Op::Add => a + b,
                Op::Sub => a - b,
                Op::Mul => a * b,
                Op::Div | Op::FloorDiv | Op::Mod if b == 0.0 => {
                    return Err(Exception::ZERO);
                }
                Op::Div => a / b,
                Op::FloorDiv => float::divmod(a, b).0,
                Op::Mod => float::divmod(a, b).1,
            }
            .into());
        }
        Self::integers(self.integer()?, op, other.integer()?, python)
    }

    #[inline]
    fn integers(a: PyInt, op: Op, b: PyInt, python: Python) -> Result<Self> {
        Ok(match op {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div => return Ok(a.true_div(b)?.into()),
            Op::FloorDiv => a.divmod(b)?.0,
            Op::Mod => a.modulo(b)?,
            Op::Pow => return power::int(a, b, python),
        }
        .into())
    }
}

macro_rules! bitwise {
    ($trait:ident, $method:ident) => {
        impl $trait for PyNumber {
            type Output = Result<Self>;

            fn $method(self, other: Self) -> Result<Self> {
                Ok(match (self, other) {
                    (Self::Bool(a), Self::Bool(b)) => a.$method(b).into(),
                    (a, b) => a.integer()?.$method(b.integer()?).into(),
                })
            }
        }
    };
}
bitwise!(BitAnd, bitand);
bitwise!(BitOr, bitor);
bitwise!(BitXor, bitxor);

impl PartialEq for PyNumber {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Complex(a), Self::Complex(b)) => a == b,
            (Self::Complex(z), n) | (n, Self::Complex(z)) => z.im == 0.0 && *n == Self::Float(z.re),
            _ => self.partial_cmp(other) == Some(Ordering::Equal),
        }
    }
}

impl PartialOrd for PyNumber {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Bool(b), n) => Self::Int(i64::from(*b).into()).partial_cmp(n),
            (n, Self::Bool(b)) => n.partial_cmp(&Self::Int(i64::from(*b).into())),
            (Self::Int(a), Self::Int(b)) => Some(a.cmp(b)),
            (Self::Float(a), Self::Float(b)) => a.partial_cmp(b),
            (Self::Int(i), Self::Float(f)) => i.compare(*f),
            (Self::Float(f), Self::Int(i)) => i.compare(*f).map(Ordering::reverse),
            _ => (self == other).then_some(Ordering::Equal),
        }
    }
}
