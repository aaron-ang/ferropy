use std::{
    cmp::Ordering,
    fmt,
    ops::{Add, BitAnd, BitOr, BitXor, Mul, Neg, Not, Sub},
    str::FromStr,
};

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{FromPrimitive, ToPrimitive, Zero};

use crate::{Exception, Python, Result, format, raise, small_int};

/// An integer with inline storage for signed 64-bit values.
// Values that fit in i64 always use `Small`, so the derived `Hash` agrees with `Eq`.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct PyInt(IntRepr<Box<BigInt>>);

/// Integer storage shared by the strict and mixed backends.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum IntRepr<T> {
    /// An integer computed without allocating.
    Small(i64),
    /// A big integer or a Python object whose identity must be preserved.
    Other(T),
}

impl Zero for PyInt {
    fn zero() -> Self {
        Self::from(0)
    }

    fn is_zero(&self) -> bool {
        matches!(self.0, IntRepr::Small(0))
    }
}

impl From<i64> for PyInt {
    #[inline]
    fn from(value: i64) -> Self {
        Self(IntRepr::Small(value))
    }
}

impl From<BigInt> for PyInt {
    fn from(value: BigInt) -> Self {
        value
            .to_i64()
            .map_or_else(|| Self(IntRepr::Other(Box::new(value))), Self::from)
    }
}

impl FromStr for PyInt {
    type Err = Exception;

    fn from_str(text: &str) -> Result<Self> {
        let (digits, radix) = match text.as_bytes() {
            [b'0', b'x' | b'X', ..] => (&text[2..], 16),
            [b'0', b'o' | b'O', ..] => (&text[2..], 8),
            [b'0', b'b' | b'B', ..] => (&text[2..], 2),
            _ => (text, 10),
        };
        BigInt::parse_bytes(digits.replace('_', "").as_bytes(), radix)
            .map(Self::from)
            .ok_or_else(|| raise!(ValueError, "invalid integer literal"))
    }
}

// CPython's default `sys.get_int_max_str_digits()`.
pub(crate) const MAX_STR_DIGITS: usize = 4300;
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
        if let IntRepr::Other(n) = &self.0
            && n.bits() >= MAX_STR_BITS
        {
            return Err(Exception::STR_DIGITS);
        }
        let text = self.to_string();
        if text.trim_start_matches('-').len() > MAX_STR_DIGITS {
            return Err(Exception::STR_DIGITS);
        }
        Ok(text)
    }
}

/// Decimal text without Python's digit limit. Use [`PyInt::to_str`] for output.
impl fmt::Display for PyInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            IntRepr::Small(n) => n.fmt(f),
            IntRepr::Other(n) => n.fmt(f),
        }
    }
}

impl Ord for PyInt {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (IntRepr::Small(a), IntRepr::Small(b)) => a.cmp(b),
            (IntRepr::Other(a), IntRepr::Other(b)) => a.cmp(b),
            (IntRepr::Small(_), IntRepr::Other(b)) => b.as_ref().cmp(&BigInt::ZERO).reverse(),
            (IntRepr::Other(a), IntRepr::Small(_)) => a.as_ref().cmp(&BigInt::ZERO),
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
                if let (IntRepr::Small(a), IntRepr::Small(b)) = (&self.0, &rhs.0)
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

macro_rules! bitwise {
    ($trait:ident, $method:ident) => {
        impl $trait for PyInt {
            type Output = Self;
            #[inline]
            fn $method(self, rhs: Self) -> Self {
                if let (IntRepr::Small(a), IntRepr::Small(b)) = (&self.0, &rhs.0) {
                    return Self::from(a.$method(b));
                }
                big(self, rhs, $trait::$method)
            }
        }
    };
}

bitwise!(BitAnd, bitand);
bitwise!(BitOr, bitor);
bitwise!(BitXor, bitxor);

impl Not for PyInt {
    type Output = Self;
    #[inline]
    fn not(self) -> Self {
        match self.0 {
            IntRepr::Small(n) => Self::from(!n),
            IntRepr::Other(n) => Self::from(!*n),
        }
    }
}

impl Neg for PyInt {
    type Output = Self;
    fn neg(self) -> Self {
        Self::from(0) - self
    }
}

impl PyInt {
    /// Format as binary with a `0b` prefix, as Python's `bin` does.
    #[must_use]
    pub fn bin(&self) -> String {
        self.format_radix(2, "0b")
    }

    /// Format as octal with a `0o` prefix, as Python's `oct` does.
    #[must_use]
    pub fn oct(&self) -> String {
        self.format_radix(8, "0o")
    }

    /// Format as lowercase hexadecimal with a `0x` prefix, as Python's `hex` does.
    #[must_use]
    pub fn hex(&self) -> String {
        self.format_radix(16, "0x")
    }

    fn format_radix(&self, radix: u32, prefix: &str) -> String {
        let digits = self.magnitude_radix(radix);
        if *self < Self::from(0) {
            format!("-{prefix}{digits}")
        } else {
            format!("{prefix}{digits}")
        }
    }

    /// Convert to an index as `PyNumber_AsSsize_t` does.
    pub(crate) fn index(&self) -> Result<isize> {
        self.small()
            .and_then(|n| isize::try_from(n).ok())
            .ok_or_else(|| {
                raise!(
                    OverflowError,
                    "cannot fit 'int' into an index-sized integer"
                )
            })
    }

    /// Convert to a C `int`, as `CPython` converts some arguments.
    pub(crate) fn c_int(&self) -> Result<i32> {
        self.small()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| raise!(OverflowError, "int too large to convert to C int"))
    }

    pub(crate) fn into_big(self) -> BigInt {
        match self.0 {
            IntRepr::Small(n) => n.into(),
            IntRepr::Other(n) => *n,
        }
    }

    // The digits of the absolute value in base 2, 8 or 16, in lowercase.
    pub(crate) fn magnitude_radix(&self, radix: u32) -> String {
        match &self.0 {
            IntRepr::Small(n) => {
                let n = n.unsigned_abs();
                match radix {
                    2 => format!("{n:b}"),
                    8 => format!("{n:o}"),
                    _ => format!("{n:x}"),
                }
            }
            IntRepr::Other(n) => n.magnitude().to_str_radix(radix),
        }
    }

    /// The value if it fits in an `i64`.
    #[inline]
    #[must_use]
    pub fn small(&self) -> Option<i64> {
        match self.0 {
            IntRepr::Small(n) => Some(n),
            IntRepr::Other(_) => None,
        }
    }

    /// The value if it does not fit in an `i64`.
    #[must_use]
    pub fn big(&self) -> Option<&BigInt> {
        match &self.0 {
            IntRepr::Small(_) => None,
            IntRepr::Other(n) => Some(n),
        }
    }

    pub(crate) fn float(&self) -> Result<f64> {
        match &self.0 {
            IntRepr::Small(n) => n.to_f64(),
            IntRepr::Other(n) => n.to_f64(),
        }
        .filter(|f| f.is_finite())
        .ok_or(Exception::OVERFLOW)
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
    #[inline]
    pub fn true_div(self, divisor: Self) -> Result<f64> {
        if let (Some(x), Some(y)) = (self.small(), divisor.small())
            && let Some(value) = small_int::true_div(x, y)
        {
            return Ok(value);
        }
        self.true_div_big(divisor)
    }

    #[inline(never)]
    fn true_div_big(self, divisor: Self) -> Result<f64> {
        let denominator = divisor.into_big();
        if denominator.is_zero() {
            return Err(Exception::ZERO);
        }
        // Round the exact ratio once. Converting either operand to f64 first loses bits above 2^53.
        BigRational::new_raw(self.into_big(), denominator)
            .to_f64()
            .filter(|value| value.is_finite())
            .ok_or(Exception::OVERFLOW)
    }

    /// Return the remainder with the divisor's sign, as Python's `%` does.
    ///
    /// # Errors
    /// Raises zero division for a zero divisor.
    #[inline]
    pub fn modulo(self, divisor: Self) -> Result<Self> {
        if let (Some(x), Some(y)) = (self.small(), divisor.small())
            && let Some(value) = small_int::modulo(x, y)
        {
            return Ok(value.into());
        }
        self.modulo_big(divisor)
    }

    #[inline(never)]
    fn modulo_big(self, divisor: Self) -> Result<Self> {
        if divisor.small() == Some(0) {
            return Err(Exception::ZERO);
        }
        Ok(self.into_big().mod_floor(&divisor.into_big()).into())
    }

    /// Return the floor quotient and a remainder with the divisor's sign.
    ///
    /// # Errors
    /// Raises zero division for a zero divisor.
    #[inline]
    pub fn divmod(self, divisor: Self) -> Result<(Self, Self)> {
        if let (Some(a), Some(b)) = (self.small(), divisor.small())
            && let Some((q, r)) = small_int::divmod(a, b)
        {
            return Ok((q.into(), r.into()));
        }
        self.divmod_big(divisor)
    }

    #[inline(never)]
    fn divmod_big(self, divisor: Self) -> Result<(Self, Self)> {
        if divisor.small() == Some(0) {
            return Err(Exception::ZERO);
        }
        let (q, r) = self.into_big().div_mod_floor(&divisor.into_big());
        Ok((q.into(), r.into()))
    }

    /// Shift left, as Python's `<<` does.
    ///
    /// # Errors
    /// Raises `ValueError` for a negative count, and `OverflowError` or
    /// `MemoryError` for a result too large to hold.
    #[inline]
    pub fn shift_left(self, count: &Self, python: Python) -> Result<Self> {
        if let (Some(n), Some(count @ 0..64)) = (self.small(), count.small())
            && (n << count) >> count == n
        {
            return Ok(Self::from(n << count));
        }
        self.shift_left_big(count, python)
    }

    #[inline(never)]
    fn shift_left_big(self, count: &Self, python: Python) -> Result<Self> {
        if *count < Self::from(0) {
            return Err(raise!(ValueError, "negative shift count"));
        }
        if self.is_zero() {
            return Ok(self);
        }
        // `MAX_LONG_DIGITS` in CPython's longintrepr.h, which 3.14 lowered. A
        // result with more 30-bit digits overflows before memory runs out.
        let limit = if python >= Python::V3_14 {
            (i64::MAX - 1) / 30
        } else {
            (i64::MAX - 24) / 4
        };
        let value = self.into_big();
        let count = count.clone().into_big();
        let digits: BigInt = (&count + 29_u32) / 30_u32 + value.bits().div_ceil(30);
        if digits > limit.into() {
            return Err(raise!(OverflowError, "too many digits in integer"));
        }
        let count = u64::try_from(count).map_err(|_| format::MEMORY)?;
        format::reserve(count / 8)?;
        Ok((value << count).into())
    }

    /// Shift right, rounding down, as Python's `>>` does.
    ///
    /// # Errors
    /// Raises `ValueError` for a negative count.
    #[inline]
    pub fn shift_right(self, count: &Self) -> Result<Self> {
        if let (Some(n), Some(count @ 0..)) = (self.small(), count.small()) {
            return Ok(Self::from(n >> count.min(63)));
        }
        self.shift_right_big(count)
    }

    #[inline(never)]
    fn shift_right_big(self, count: &Self) -> Result<Self> {
        if *count < Self::from(0) {
            return Err(raise!(ValueError, "negative shift count"));
        }
        // A count that exceeds every bit leaves only the sign.
        let sign = Self::from(if self < Self::from(0) { -1 } else { 0 });
        Ok(match count.small() {
            Some(count) => (self.into_big() >> count.unsigned_abs()).into(),
            None => sign,
        })
    }
}
