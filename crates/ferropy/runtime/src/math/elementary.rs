//! The elementary functions of `math`, which take and return binary64 numbers,
//! and the logarithms, which also take integers beyond the float range.

use std::f64::consts;

use num_traits::ToPrimitive;

use crate::conversion::Real;
use crate::{Exception, ExceptionKind, PyInt, Python, Result, float, identity, raise};

// The message prefixes of `CPython`'s domain errors. The argument's repr
// completes each one.
const UNIT_RANGE: &str = "expected a number in range from -1 up to 1, got ";
const NOT_LESS_THAN_ONE: &str = "expected argument value not less than 1, got ";
const BETWEEN_UNIT: &str = "expected a number between -1 and 1, got ";
const FINITE: &str = "expected a finite input, got ";
const NONNEGATIVE: &str = "expected a nonnegative input, got ";
const ABOVE_MINUS_ONE: &str = "expected argument value > -1, got ";
const POSITIVE: &str = "expected a positive input, got ";
const GAMMA: &str = "expected a noninteger or positive integer, got ";

fn domain(x: f64, expected: Option<&str>) -> Exception {
    match expected {
        Some(prefix) => raise!(ValueError, "{prefix}{}", float::display(x)),
        None => raise!(ValueError, "math domain error"),
    }
}

// Check a one-argument result. A NaN from a number is a domain error. An
// infinity from a finite argument overflows when `overflows` is set, and is a
// domain error otherwise.
fn unary(x: f64, r: f64, overflows: bool, expected: Option<&str>) -> Result<f64> {
    if r.is_nan() && !x.is_nan() {
        return Err(domain(x, expected));
    }
    if r.is_infinite() && x.is_finite() {
        return Err(if overflows {
            raise!(OverflowError, "math range error")
        } else {
            domain(x, expected)
        });
    }
    Ok(identity::fresh(r))
}

// Check a two-argument result. Only a NaN from numbers and an infinity from
// finite arguments are errors, since no two-argument function underflows.
fn binary(x: f64, y: f64, r: f64) -> Result<f64> {
    if r.is_nan() && !x.is_nan() && !y.is_nan() {
        return Err(domain(x, None));
    }
    if r.is_infinite() && x.is_finite() && y.is_finite() {
        return Err(raise!(OverflowError, "math range error"));
    }
    Ok(identity::fresh(r))
}

/// `math.acos`: the arc cosine of `x`, in radians.
///
/// # Errors
///
/// Raises `ValueError` for `x` outside [-1, 1].
pub fn acos(x: f64) -> Result<f64> {
    unary(x, x.acos(), false, Some(UNIT_RANGE))
}

/// `math.acosh`: the inverse hyperbolic cosine of `x`.
///
/// # Errors
///
/// Raises `ValueError` for `x` below 1.
pub fn acosh(x: f64) -> Result<f64> {
    unary(x, libm::acosh(x), false, Some(NOT_LESS_THAN_ONE))
}

/// `math.asin`: the arc sine of `x`, in radians.
///
/// # Errors
///
/// Raises `ValueError` for `x` outside [-1, 1].
pub fn asin(x: f64) -> Result<f64> {
    unary(x, x.asin(), false, Some(UNIT_RANGE))
}

/// `math.asinh`: the inverse hyperbolic sine of `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn asinh(x: f64) -> Result<f64> {
    unary(x, libm::asinh(x), false, None)
}

/// `math.atan`: the arc tangent of `x`, in radians.
///
/// # Errors
///
/// Never fails for a number.
pub fn atan(x: f64) -> Result<f64> {
    unary(x, x.atan(), false, None)
}

/// `math.atan2`: the arc tangent of `y / x`, using the signs of both.
///
/// # Errors
///
/// Never fails for numbers.
pub fn atan2(y: f64, x: f64) -> Result<f64> {
    binary(y, x, y.atan2(x))
}

/// `math.atanh`: the inverse hyperbolic tangent of `x`.
///
/// # Errors
///
/// Raises `ValueError` for `x` outside (-1, 1), including the infinities.
pub fn atanh(x: f64) -> Result<f64> {
    unary(x, libm::atanh(x), false, Some(BETWEEN_UNIT))
}

/// `math.cbrt`: the cube root of `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn cbrt(x: f64) -> Result<f64> {
    unary(x, x.cbrt(), false, None)
}

/// `math.cos`: the cosine of `x`, in radians.
///
/// # Errors
///
/// Raises `ValueError` for an infinity.
pub fn cos(x: f64) -> Result<f64> {
    unary(x, x.cos(), false, Some(FINITE))
}

/// `math.cosh`: the hyperbolic cosine of `x`.
///
/// # Errors
///
/// Raises `OverflowError` when the result is too large.
pub fn cosh(x: f64) -> Result<f64> {
    unary(x, x.cosh(), true, None)
}

/// `math.degrees`: `x` radians in degrees.
///
/// # Errors
///
/// Never fails for a number.
pub fn degrees(x: f64) -> Result<f64> {
    Ok(identity::fresh(x * (180.0 / consts::PI)))
}

/// `math.radians`: `x` degrees in radians.
///
/// # Errors
///
/// Never fails for a number.
pub fn radians(x: f64) -> Result<f64> {
    Ok(identity::fresh(x * (consts::PI / 180.0)))
}

/// `math.erf`: the error function of `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn erf(x: f64) -> Result<f64> {
    Ok(identity::fresh(libm::erf(x)))
}

/// `math.erfc`: the complementary error function of `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn erfc(x: f64) -> Result<f64> {
    Ok(identity::fresh(libm::erfc(x)))
}

/// `math.exp`: `e` raised to `x`.
///
/// # Errors
///
/// Raises `OverflowError` when the result is too large.
pub fn exp(x: f64) -> Result<f64> {
    unary(x, x.exp(), true, None)
}

/// `math.exp2`: two raised to `x`.
///
/// # Errors
///
/// Raises `OverflowError` when the result is too large.
pub fn exp2(x: f64) -> Result<f64> {
    unary(x, x.exp2(), true, None)
}

/// `math.expm1`: `e` raised to `x`, minus one.
///
/// # Errors
///
/// Raises `OverflowError` when the result is too large.
pub fn expm1(x: f64) -> Result<f64> {
    unary(x, x.exp_m1(), true, None)
}

/// `math.fabs`: the absolute value of `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn fabs(x: f64) -> Result<f64> {
    Ok(identity::fresh(x.abs()))
}

/// `math.fma`: `x * y + z`, rounded once.
///
/// # Errors
///
/// Raises `ValueError` for an invalid operation and `OverflowError` when a
/// finite result is too large.
pub fn fma(x: f64, y: f64, z: f64) -> Result<f64> {
    let r = x.mul_add(y, z);
    if r.is_finite() {
        return Ok(identity::fresh(r));
    }
    if r.is_nan() {
        if !x.is_nan() && !y.is_nan() && !z.is_nan() {
            return Err(raise!(ValueError, "invalid operation in fma"));
        }
    } else if x.is_finite() && y.is_finite() && z.is_finite() {
        return Err(raise!(OverflowError, "overflow in fma"));
    }
    Ok(identity::fresh(r))
}

/// `math.fmod`: the remainder of `x / y` with the sign of `x`.
///
/// # Errors
///
/// Raises `ValueError` for an infinite `x` or a zero `y`.
pub fn fmod(x: f64, y: f64) -> Result<f64> {
    if y.is_infinite() && x.is_finite() {
        return Ok(identity::fresh(x));
    }
    binary(x, y, x % y)
}

/// `math.gamma`: the gamma function of `x`.
///
/// # Errors
///
/// Raises `ValueError` at zero and at the negative integers, and
/// `OverflowError` when the result is too large.
pub fn gamma(x: f64) -> Result<f64> {
    pole(x, libm::tgamma(x))
}

/// `math.lgamma`: the natural logarithm of the absolute value of the gamma
/// function of `x`.
///
/// # Errors
///
/// Raises `ValueError` at zero and at the negative integers, and
/// `OverflowError` when the result is too large.
pub fn lgamma(x: f64) -> Result<f64> {
    pole(x, libm::lgamma(x))
}

// The gamma functions are infinite at their poles, which are domain errors,
// and overflow elsewhere.
fn pole(x: f64, r: f64) -> Result<f64> {
    if r.is_infinite() && x.is_finite() && x <= 0.0 && x.fract() == 0.0 {
        return Err(domain(x, Some(GAMMA)));
    }
    unary(x, r, true, Some(GAMMA))
}

/// `math.log1p`: the natural logarithm of `1 + x`.
///
/// # Errors
///
/// Raises `ValueError` for `x` at or below -1.
pub fn log1p(x: f64) -> Result<f64> {
    unary(x, x.ln_1p(), false, Some(ABOVE_MINUS_ONE))
}

/// `math.sin`: the sine of `x`, in radians.
///
/// # Errors
///
/// Raises `ValueError` for an infinity.
pub fn sin(x: f64) -> Result<f64> {
    unary(x, x.sin(), false, Some(FINITE))
}

/// `math.sinh`: the hyperbolic sine of `x`.
///
/// # Errors
///
/// Raises `OverflowError` when the result is too large.
pub fn sinh(x: f64) -> Result<f64> {
    unary(x, x.sinh(), true, None)
}

/// `math.sqrt`: the square root of `x`.
///
/// # Errors
///
/// Raises `ValueError` for a negative `x`.
pub fn sqrt(x: f64) -> Result<f64> {
    unary(x, x.sqrt(), false, Some(NONNEGATIVE))
}

/// `math.tan`: the tangent of `x`, in radians.
///
/// # Errors
///
/// Raises `ValueError` for an infinity.
pub fn tan(x: f64) -> Result<f64> {
    unary(x, x.tan(), false, Some(FINITE))
}

/// `math.tanh`: the hyperbolic tangent of `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn tanh(x: f64) -> Result<f64> {
    unary(x, x.tanh(), false, None)
}

/// `math.pow`: `x` raised to `y`, as binary64 numbers.
///
/// # Errors
///
/// Raises `ValueError` for a zero base with a negative exponent, and for an
/// undefined result, and `OverflowError` when the result is too large.
pub fn pow(x: f64, y: f64) -> Result<f64> {
    if !x.is_finite() || !y.is_finite() {
        return Ok(identity::fresh(non_finite_pow(x, y)));
    }
    let r = x.powf(y);
    if r.is_nan() {
        return Err(domain(x, None));
    }
    if r.is_infinite() {
        return Err(if x == 0.0 {
            domain(x, None)
        } else {
            raise!(OverflowError, "math range error")
        });
    }
    Ok(identity::fresh(r))
}

#[expect(
    clippy::float_cmp,
    reason = "the special cases of `pow` are exact values"
)]
fn non_finite_pow(x: f64, y: f64) -> f64 {
    if x.is_nan() {
        return if y == 0.0 { 1.0 } else { x };
    }
    if y.is_nan() {
        return if x == 1.0 { 1.0 } else { y };
    }
    if x.is_infinite() {
        let odd = y.is_finite() && y.abs() % 2.0 == 1.0;
        return if y > 0.0 {
            if odd { x } else { x.abs() }
        } else if y == 0.0 {
            1.0
        } else if odd {
            0.0_f64.copysign(x)
        } else {
            0.0
        };
    }
    // Only `y` is infinite here.
    if x.abs() == 1.0 {
        1.0
    } else if y > 0.0 && x.abs() > 1.0 {
        y
    } else if y < 0.0 && x.abs() < 1.0 {
        -y
    } else {
        0.0
    }
}

/// `math.copysign`: the magnitude of `x` with the sign of `y`.
///
/// # Errors
///
/// Never fails for numbers.
pub fn copysign(x: f64, y: f64) -> Result<f64> {
    Ok(identity::fresh(x.copysign(y)))
}

/// `math.remainder`: the IEEE remainder of `x / y`, which is exact.
///
/// # Errors
///
/// Raises `ValueError` for an infinite `x` or a zero `y`.
pub fn remainder(x: f64, y: f64) -> Result<f64> {
    binary(x, y, libm::remainder(x, y))
}

/// `math.log`: the logarithm of `x` in `base`, or in base e when no base is
/// given. `x` and `base` may be integers beyond the float range.
///
/// # Errors
///
/// Raises `ValueError` for a non-positive `x`, `ZeroDivisionError` for a base of
/// one, and the errors that converting the arguments raises.
pub fn log(x: &dyn Real, base: Option<&dyn Real>, python: Python) -> Result<f64> {
    let num = logarithm(x, f64::ln, python)?;
    let Some(base) = base else {
        return Ok(num);
    };
    let den = logarithm(base, f64::ln, python)?;
    if den == 0.0 {
        return Err(raise!(ZeroDivisionError, "float division by zero"));
    }
    Ok(identity::fresh(num / den))
}

/// `math.log2`: the base-2 logarithm of `x`, which may be an integer beyond the
/// float range.
///
/// # Errors
///
/// Raises `ValueError` for a non-positive `x`, and the errors that converting
/// `x` raises.
pub fn log2(x: &dyn Real, python: Python) -> Result<f64> {
    logarithm(x, f64::log2, python)
}

/// `math.log10`: the base-10 logarithm of `x`, which may be an integer beyond
/// the float range.
///
/// # Errors
///
/// Raises `ValueError` for a non-positive `x`, and the errors that converting
/// `x` raises.
pub fn log10(x: &dyn Real, python: Python) -> Result<f64> {
    logarithm(x, f64::log10, python)
}

// `loghelper` of `CPython`. An integer that is too large for a float keeps
// its mantissa and exponent apart, which Python 3.15 combines with a fused
// multiply-add. From Python 3.15, an object whose float conversion overflows
// is read as its integer value when it has `__index__`.
fn logarithm(x: &dyn Real, func: fn(f64) -> f64, python: Python) -> Result<f64> {
    if let Some(n) = x.int() {
        return integer_log(&n, func, python);
    }
    match x.real() {
        Ok(value) => unary(value, func(value), false, Some(POSITIVE)),
        Err(error) if python >= Python::V3_15 && error.is(ExceptionKind::OverflowError) => {
            match x.index()? {
                Some(n) => integer_log(&n, func, python),
                None => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

fn integer_log(n: &PyInt, func: fn(f64) -> f64, python: Python) -> Result<f64> {
    if *n <= PyInt::from(0) {
        return Err(raise!(ValueError, "expected a positive input"));
    }
    match n.float() {
        Ok(x) => Ok(identity::fresh(func(x))),
        Err(error) if error.is(ExceptionKind::OverflowError) => {
            let (mantissa, exponent) = frexp_integer(n);
            Ok(identity::fresh(if python >= Python::V3_15 {
                func(2.0).mul_add(exponent, func(mantissa))
            } else {
                func(mantissa) + func(2.0) * exponent
            }))
        }
        Err(error) => Err(error),
    }
}

// The mantissa in [0.5, 1) and the exponent of a positive integer, as
// `_PyLong_Frexp` gives them: the mantissa is rounded to binary64 once.
#[expect(
    clippy::cast_precision_loss,
    reason = "the conversion rounds the top 64 bits to binary64, as CPython does"
)]
fn frexp_integer(n: &PyInt) -> (f64, f64) {
    let big = n.clone().into_big();
    let bits = big.bits();
    let shift = bits.saturating_sub(64);
    let mut top = (&big >> shift).to_u64().unwrap_or(u64::MAX);
    // A set bit below the top 64 breaks ties in the rounding of `top`.
    if big.trailing_zeros().is_some_and(|zeros| zeros < shift) {
        top |= 1;
    }
    let mantissa = top as f64 / 18_446_744_073_709_551_616.0;
    let exponent = bits as f64;
    if mantissa >= 1.0 {
        (0.5, exponent + 1.0)
    } else {
        (mantissa, exponent)
    }
}

#[cfg(test)]
mod tests;
