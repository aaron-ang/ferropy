//! Powers, ported from `CPython`'s `long_pow`, `float_pow` and `complex_pow`.

use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{Pow, Zero};

use crate::{Complex64, Exception, PyInt, PyNumber, Python, Result, complex, format, raise};

const ZERO: Exception = Exception::new(
    crate::ExceptionKind::ZeroDivisionError,
    "zero to a negative or complex power",
);

/// Raise an integer to an integer power. A negative exponent gives a float.
#[inline]
pub(crate) fn int(base: PyInt, exponent: PyInt, python: Python) -> Result<PyNumber> {
    if let (Some(x), Some(y)) = (base.small(), exponent.small())
        && let Ok(y) = u32::try_from(y)
        && let Some(value) = x.checked_pow(y)
    {
        return Ok(PyInt::from(value).into());
    }
    big(base, exponent, python)
}

#[inline(never)]
fn big(base: PyInt, exponent: PyInt, python: Python) -> Result<PyNumber> {
    if exponent < PyInt::from(0) {
        return float(base.float()?, exponent.float()?, python);
    }
    let exponent = exponent.into_big();
    let result = match base.small() {
        Some(n @ (0 | 1)) => return Ok(PyInt::from(n).into()),
        Some(-1) => return Ok(PyInt::from(if exponent.is_odd() { -1 } else { 1 }).into()),
        _ => base.into_big(),
    };
    // The result has more than `exponent * (bits - 1)` bits.
    let exponent = u64::try_from(exponent).map_err(|_| format::MEMORY)?;
    let bits = exponent
        .checked_mul(result.bits() - 1)
        .ok_or(format::MEMORY)?;
    format::reserve(bits / 8)?;
    Ok(PyInt::from(Pow::pow(result, exponent)).into())
}

/// Raise `base` to `exponent` modulo `modulus`, as three-argument `pow` does.
///
/// # Errors
/// Raises `ValueError` when `modulus` is zero or when `exponent` is negative
/// and `base` is not invertible modulo `modulus`.
pub fn int_mod(base: PyInt, exponent: PyInt, modulus: PyInt) -> Result<PyInt> {
    if modulus.is_zero() {
        return Err(raise!(ValueError, "pow() 3rd argument cannot be 0"));
    }
    let negative_mod = modulus < PyInt::from(0);
    let m_abs = if negative_mod { -modulus } else { modulus };
    if m_abs == PyInt::from(1) {
        return Ok(PyInt::from(0));
    }
    let m_big = m_abs.into_big();
    let b_big = base.into_big().mod_floor(&m_big);
    let mut result = if exponent < PyInt::from(0) {
        let egcd = b_big.extended_gcd(&m_big);
        if egcd.gcd != BigInt::from(1) {
            return Err(raise!(
                ValueError,
                "base is not invertible for the given modulus"
            ));
        }
        let inv = egcd.x.mod_floor(&m_big);
        let e_big = (-exponent).into_big();
        inv.modpow(&e_big, &m_big)
    } else {
        let e_big = exponent.into_big();
        b_big.modpow(&e_big, &m_big)
    };
    if negative_mod && !result.is_zero() {
        result -= m_big;
    }
    Ok(PyInt::from(result))
}

#[expect(clippy::float_cmp, reason = "the remainder is exact")]
fn is_odd(value: f64) -> bool {
    value.abs() % 2.0 == 1.0
}

/// Raise a float to a float power. A negative base with a fractional exponent
/// gives a complex number.
#[expect(
    clippy::float_cmp,
    reason = "the special cases of `float_pow` hold for exact values"
)]
pub(crate) fn float(base: f64, exponent: f64, python: Python) -> Result<PyNumber> {
    let odd = is_odd(exponent);
    let result = if exponent == 0.0 {
        1.0
    } else if base.is_nan() {
        base
    } else if exponent.is_nan() {
        if base == 1.0 { 1.0 } else { exponent }
    } else if exponent.is_infinite() {
        let base = base.abs();
        if base == 1.0 {
            1.0
        } else if (exponent > 0.0) == (base > 1.0) {
            f64::INFINITY
        } else {
            0.0
        }
    } else if base == 0.0 && exponent < 0.0 {
        return Err(ZERO);
    } else if base.is_infinite() || base == 0.0 {
        let magnitude = if (exponent > 0.0) == (base == 0.0) {
            0.0
        } else {
            f64::INFINITY
        };
        if odd {
            f64::copysign(magnitude, base)
        } else {
            magnitude
        }
    } else if base < 0.0 && exponent != exponent.floor() {
        let base = Complex64::new(base, 0.0);
        return Ok(complex(base, Complex64::new(exponent, 0.0), python)?.into());
    } else {
        let result = base.abs().powf(exponent);
        if result.is_infinite() {
            return Err(Exception::OVERFLOW);
        }
        if base < 0.0 && odd { -result } else { result }
    };
    Ok(result.into())
}

/// Raise a complex number to a complex power.
#[expect(
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    reason = "small integer exponents are exact"
)]
pub(crate) fn complex(base: Complex64, exponent: Complex64, python: Python) -> Result<Complex64> {
    let small_integer =
        exponent.im == 0.0 && exponent.re == exponent.re.floor() && exponent.re.abs() <= 100.0;
    let result = if small_integer {
        let power = complex_integer(base, (exponent.re.abs() as i64).unsigned_abs(), python);
        if exponent.re > 0.0 {
            power
        } else if power == Complex64::new(0.0, 0.0) {
            return Err(ZERO);
        } else {
            complex::divide(Complex64::new(1.0, 0.0), power, python)?
        }
    } else if base == Complex64::new(0.0, 0.0) {
        if exponent.im != 0.0 || exponent.re < 0.0 {
            return Err(ZERO);
        }
        Complex64::new(0.0, 0.0)
    } else {
        let radius = base.re.hypot(base.im);
        let angle = base.im.atan2(base.re);
        let mut length = radius.powf(exponent.re);
        let mut phase = angle * exponent.re;
        if exponent.im != 0.0 {
            length *= (-angle * exponent.im).exp();
            phase += exponent.im * radius.ln();
        }
        Complex64::new(length * phase.cos(), length * phase.sin())
    };
    if result.re.is_infinite() || result.im.is_infinite() {
        return Err(raise!(OverflowError, "complex exponentiation"));
    }
    Ok(result)
}

// Square and multiply in the order `c_powu` uses, which decides the rounding.
fn complex_integer(base: Complex64, exponent: u64, python: Python) -> Complex64 {
    let mut result = Complex64::new(1.0, 0.0);
    let mut square = base;
    let mut rest = exponent;
    while rest > 0 {
        if rest % 2 == 1 {
            result = complex::product(result, square, python);
        }
        rest /= 2;
        square = complex::product(square, square, python);
    }
    result
}
