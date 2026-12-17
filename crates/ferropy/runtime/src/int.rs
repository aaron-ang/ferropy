use std::{
    cmp::Ordering,
    fmt,
    ops::{Add, Mul, Neg, Sub},
    str::FromStr,
};

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{FromPrimitive, ToPrimitive, Zero};

use crate::{Op, Python, Result, RuntimeError, error::Operands};

/// An integer with inline storage for signed 64-bit values.
// Values that fit in i64 always use `Small`, so the derived `Hash` agrees with `Eq`.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct PyInt(Repr);

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
enum Repr {
    Small(i64),
    Big(BigInt),
}

impl From<i64> for PyInt {
    #[inline]
    fn from(value: i64) -> Self {
        Self(Repr::Small(value))
    }
}

impl From<BigInt> for PyInt {
    fn from(value: BigInt) -> Self {
        value
            .to_i64()
            .map_or_else(|| Self(Repr::Big(value)), Self::from)
    }
}

impl FromStr for PyInt {
    type Err = RuntimeError;

    fn from_str(text: &str) -> Result<Self> {
        let (digits, radix) = match text.as_bytes() {
            [b'0', b'x' | b'X', ..] => (&text[2..], 16),
            [b'0', b'o' | b'O', ..] => (&text[2..], 8),
            [b'0', b'b' | b'B', ..] => (&text[2..], 2),
            _ => (text, 10),
        };
        BigInt::parse_bytes(digits.replace('_', "").as_bytes(), radix)
            .map(Self::from)
            .ok_or(RuntimeError::new("ValueError: invalid integer literal"))
    }
}

// CPython's default `sys.get_int_max_str_digits()`.
const MAX_STR_DIGITS: usize = 4300;
// 2^14285 exceeds 10^4300, so values this wide have too many digits.
const MAX_STR_BITS: u64 = 14286;

impl PyInt {
    /// Convert to decimal text as Python's `str` does.
    ///
    /// # Errors
    /// Raises `ValueError` above Python's default limit of 4300 digits.
    pub fn to_str(&self) -> Result<String> {
        // Reject from the bit length first, as CPython does, so huge values
        // fail before an expensive decimal conversion.
        if let Repr::Big(n) = &self.0
            && n.bits() >= MAX_STR_BITS
        {
            return Err(RuntimeError::STR_DIGITS);
        }
        let text = self.to_string();
        if text.trim_start_matches('-').len() > MAX_STR_DIGITS {
            return Err(RuntimeError::STR_DIGITS);
        }
        Ok(text)
    }
}

/// Decimal text without Python's digit limit. Use [`PyInt::to_str`] for output.
impl fmt::Display for PyInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Repr::Small(n) => n.fmt(f),
            Repr::Big(n) => n.fmt(f),
        }
    }
}

impl Ord for PyInt {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Repr::Small(a), Repr::Small(b)) => a.cmp(b),
            (Repr::Big(a), Repr::Big(b)) => a.cmp(b),
            (Repr::Small(_), Repr::Big(b)) => b.cmp(&BigInt::ZERO).reverse(),
            (Repr::Big(a), Repr::Small(_)) => a.cmp(&BigInt::ZERO),
        }
    }
}

impl PartialOrd for PyInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

macro_rules! arithmetic {
    ($trait:ident, $method:ident, $checked:ident) => {
        impl $trait for PyInt {
            type Output = Self;
            #[inline]
            fn $method(self, rhs: Self) -> Self {
                if let (Repr::Small(a), Repr::Small(b)) = (&self.0, &rhs.0)
                    && let Some(value) = a.$checked(*b)
                {
                    return Self::from(value);
                }
                big(self, rhs, $trait::$method)
            }
        }
    };
}
// The wide path stays out of line, so the small path inlines into callers.
#[inline(never)]
fn big(a: PyInt, b: PyInt, op: fn(BigInt, BigInt) -> BigInt) -> PyInt {
    op(a.into_big(), b.into_big()).into()
}

arithmetic!(Add, add, checked_add);
arithmetic!(Sub, sub, checked_sub);
arithmetic!(Mul, mul, checked_mul);

impl Neg for PyInt {
    type Output = Self;
    fn neg(self) -> Self {
        Self::from(0) - self
    }
}

impl PyInt {
    pub(crate) fn into_big(self) -> BigInt {
        match self.0 {
            Repr::Small(n) => n.into(),
            Repr::Big(n) => n,
        }
    }

    // The digits of the absolute value in base 2, 8 or 16, in lowercase.
    pub(crate) fn magnitude_radix(&self, radix: u32) -> String {
        match &self.0 {
            Repr::Small(n) => {
                let n = n.unsigned_abs();
                match radix {
                    2 => format!("{n:b}"),
                    8 => format!("{n:o}"),
                    _ => format!("{n:x}"),
                }
            }
            Repr::Big(n) => n.magnitude().to_str_radix(radix),
        }
    }

    /// The value if it fits in an `i64`.
    #[inline]
    #[must_use]
    pub fn small(&self) -> Option<i64> {
        match self.0 {
            Repr::Small(n) => Some(n),
            Repr::Big(_) => None,
        }
    }

    /// The value if it does not fit in an `i64`.
    #[must_use]
    pub fn big(&self) -> Option<&BigInt> {
        match &self.0 {
            Repr::Small(_) => None,
            Repr::Big(n) => Some(n),
        }
    }

    pub(crate) fn float(&self) -> Result<f64> {
        match &self.0 {
            Repr::Small(n) => n.to_f64(),
            Repr::Big(n) => n.to_f64(),
        }
        .filter(|f| f.is_finite())
        .ok_or(RuntimeError::OVERFLOW)
    }

    // Preserve low integer bits when the float lies beyond the exact integer range of f64.
    pub(crate) fn compare(&self, f: f64) -> Option<Ordering> {
        if f.is_infinite() {
            return 0.0_f64.partial_cmp(&f);
        }
        let integer = Self::from(BigInt::from_f64(f)?);
        Some(
            self.cmp(&integer)
                .then_with(|| 0.0_f64.partial_cmp(&f.fract()).unwrap_or(Ordering::Equal)),
        )
    }

    /// Divide integers and round the result once to binary64.
    ///
    /// # Errors
    /// Raises zero division or overflow when no finite result is possible.
    pub fn true_div(self, divisor: Self) -> Result<f64> {
        let denominator = divisor.into_big();
        if denominator.is_zero() {
            return Err(RuntimeError::ZERO);
        }
        // Round the exact ratio once. Converting either operand to f64 first loses bits above 2^53.
        BigRational::new_raw(self.into_big(), denominator)
            .to_f64()
            .filter(|value| value.is_finite())
            .ok_or(RuntimeError::OVERFLOW)
    }

    /// Return the remainder with the divisor's sign, as Python's `%` does.
    ///
    /// # Errors
    /// Raises zero division for a zero divisor, with `python`'s message.
    pub fn modulo(self, divisor: Self, python: Python) -> Result<Self> {
        if divisor.small() == Some(0) {
            return Err(RuntimeError::zero_division(Op::Mod, Operands::Int, python));
        }
        if let (Some(a), Some(b)) = (self.small(), divisor.small()) {
            // `i64::MIN % -1` wraps to the exact remainder, 0. A nonzero
            // remainder takes the dividend's sign, and adding the divisor
            // gives it the divisor's sign without overflow.
            let r = a.wrapping_rem(b);
            let r = if r != 0 && (r < 0) != (b < 0) {
                r + b
            } else {
                r
            };
            return Ok(r.into());
        }
        Ok(self.into_big().mod_floor(&divisor.into_big()).into())
    }

    /// Return the floor quotient and a remainder with the divisor's sign.
    ///
    /// # Errors
    /// Raises zero division for a zero divisor, with the message `python`
    /// reports for `//`.
    #[inline]
    pub fn divmod(self, divisor: Self, python: Python) -> Result<(Self, Self)> {
        if let (Some(a), Some(b)) = (self.small(), divisor.small())
            && b != 0
            && (a, b) != (i64::MIN, -1)
        {
            let (q, r) = a.div_mod_floor(&b);
            return Ok((q.into(), r.into()));
        }
        self.divmod_big(divisor, python)
    }

    #[inline(never)]
    fn divmod_big(self, divisor: Self, python: Python) -> Result<(Self, Self)> {
        if divisor.small() == Some(0) {
            return Err(RuntimeError::zero_division(
                Op::FloorDiv,
                Operands::Int,
                python,
            ));
        }
        let (q, r) = self.into_big().div_mod_floor(&divisor.into_big());
        Ok((q.into(), r.into()))
    }
}
