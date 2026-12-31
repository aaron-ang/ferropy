//! The functions of `math` that read or build the bits of a binary64 number,
//! the predicates on it, and the comparisons that tolerate error.

use num_traits::ToPrimitive;

use crate::{PyInt, PyTuple, Result, Value, identity, raise};

const SIGN: u64 = 1 << 63;
const FRACTION: u64 = (1 << 52) - 1;
// The exponent field of a normal number is biased by 1023, and the first
// normal exponent is -1022.
const BIAS: i64 = 1023;
const MIN_NORMAL_EXPONENT: i64 = -1022;
const MAX_EXPONENT: i64 = 1023;
// The exponent of the least subnormal, which is also the exponent of the least
// bit of every subnormal's mantissa.
const LEAST_SUBNORMAL: i64 = -1074;

/// `math.frexp`: the mantissa in [0.5, 1) and the exponent of `x`, so that
/// `x` is the mantissa times two to the exponent.
///
/// # Errors
///
/// Never fails for a number.
pub fn frexp(x: f64) -> Result<PyTuple> {
    let (mantissa, exponent) = if x.is_finite() && x != 0.0 {
        split(x)
    } else {
        (x, 0)
    };
    Ok(PyTuple::new(vec![
        Value::Float(identity::fresh(mantissa)),
        Value::Int(exponent.into()),
    ]))
}

// The mantissa and exponent of a finite nonzero number.
pub(super) fn split(x: f64) -> (f64, i64) {
    // A subnormal is scaled into the normal range first. Scaling by a power of
    // two is exact there.
    let (scaled, adjust) = if x.abs() < f64::MIN_POSITIVE {
        (x * 2.0_f64.powi(54), -54)
    } else {
        (x, 0)
    };
    let bits = scaled.to_bits();
    let field = (bits >> 52) & 0x7ff;
    let mantissa = f64::from_bits((bits & !(0x7ff << 52)) | (1022 << 52));
    let exponent = i64::try_from(field).map_or(0, |field| field - 1022) + adjust;
    (mantissa, exponent)
}

/// `math.modf`: the fractional and integer parts of `x`, both with the sign of
/// `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn modf(x: f64) -> Result<PyTuple> {
    let (fraction, whole) = if x.is_infinite() {
        (0.0_f64.copysign(x), x)
    } else if x.is_nan() {
        (x, x)
    } else {
        let whole = x.trunc();
        ((x - whole).copysign(x), whole)
    };
    Ok(PyTuple::new(vec![
        Value::Float(identity::fresh(fraction)),
        Value::Float(identity::fresh(whole)),
    ]))
}

/// `math.ldexp`: `x` times two to the power `i`, for an integer of any size.
///
/// # Errors
///
/// Raises `OverflowError` when the result is too large. A result too small
/// for a float rounds to zero.
pub fn ldexp(x: f64, i: &PyInt) -> Result<f64> {
    let exponent = i.small().unwrap_or(if *i < PyInt::from(0) {
        i64::MIN
    } else {
        i64::MAX
    });
    let r = scale(x, exponent);
    if r.is_infinite() && x.is_finite() {
        return Err(raise!(OverflowError, "math range error"));
    }
    Ok(identity::fresh(r))
}

// `x * 2**exponent`, rounded once. A subnormal result is rounded at its
// own precision, which a scaling in two steps would round twice.
pub(super) fn scale(x: f64, exponent: i64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let bits = x.to_bits();
    let sign = bits & SIGN;
    let field = (bits >> 52) & 0x7ff;
    let fraction = bits & FRACTION;
    // The value is `mantissa * 2**lowest`, where the mantissa is an integer.
    let (mantissa, lowest) = if field == 0 {
        (fraction, LEAST_SUBNORMAL)
    } else {
        (
            fraction | 1 << 52,
            i64::try_from(field).map_or(0, |f| f - 1075),
        )
    };
    let lowest = lowest.saturating_add(exponent);
    let width = 64 - mantissa.leading_zeros();
    let top = lowest.saturating_add(i64::from(width) - 1);
    if top > MAX_EXPONENT {
        return f64::INFINITY.copysign(x);
    }
    if top >= MIN_NORMAL_EXPONENT {
        // The mantissa has at most 53 bits, so the normal result is exact.
        let aligned = mantissa << (53 - width);
        let field = u64::try_from(top + BIAS).unwrap_or(0);
        return f64::from_bits(sign | field << 52 | (aligned & FRACTION));
    }
    // A subnormal result has units of the least subnormal.
    let shift = lowest.saturating_add(-LEAST_SUBNORMAL);
    let units = if shift >= 0 {
        mantissa << shift
    } else {
        round_shift(mantissa, shift.unsigned_abs())
    };
    f64::from_bits(sign | units)
}

// `mantissa / 2**drop`, rounded to the nearest integer with ties to even.
fn round_shift(mantissa: u64, drop: u64) -> u64 {
    // Beyond 53 bits the quotient is zero, and a remainder of exactly one half
    // needs a power of two above the mantissa.
    if drop >= 64 {
        return 0;
    }
    let quotient = mantissa >> drop;
    let remainder = mantissa & ((1 << drop) - 1);
    let half = 1 << (drop - 1);
    if remainder > half || (remainder == half && quotient & 1 == 1) {
        quotient + 1
    } else {
        quotient
    }
}

/// `math.nextafter`: the next float after `x` toward `y`. With `steps`, it is
/// the float that many steps away, and `steps` of `None` takes one step.
///
/// # Errors
///
/// Raises `ValueError` for negative `steps`.
pub fn nextafter(x: f64, y: f64, steps: Option<&PyInt>) -> Result<f64> {
    let Some(steps) = steps else {
        return Ok(identity::fresh(libm::nextafter(x, y)));
    };
    if *steps < PyInt::from(0) {
        return Err(raise!(ValueError, "steps must be a non-negative integer"));
    }
    // A count beyond `u64` is clamped, as no float is that many steps away.
    let steps = match steps.small() {
        Some(steps) => u64::try_from(steps).ok(),
        None => steps.big().and_then(ToPrimitive::to_u64),
    };
    let steps = steps.unwrap_or(u64::MAX);
    Ok(identity::fresh(step(x, y, steps)))
}

// `steps` representable floats from `x` toward `y`, where the bit patterns of
// the magnitudes move together, and across zero when the signs differ.
fn step(x: f64, y: f64, steps: u64) -> f64 {
    if steps == 0 || x.is_nan() {
        return x;
    }
    if y.is_nan() {
        return y;
    }
    let (ux, uy) = (x.to_bits(), y.to_bits());
    if ux == uy {
        return x;
    }
    let (ax, ay) = (ux & !SIGN, uy & !SIGN);
    if (ux ^ uy) & SIGN != 0 {
        if ax + ay <= steps {
            y
        } else if ax < steps {
            f64::from_bits((uy & SIGN) | (steps - ax))
        } else {
            f64::from_bits(ux.wrapping_sub(steps))
        }
    } else if ax > ay {
        if ax - ay >= steps {
            f64::from_bits(ux.wrapping_sub(steps))
        } else {
            y
        }
    } else if ay - ax >= steps {
        f64::from_bits(ux.wrapping_add(steps))
    } else {
        y
    }
}

/// `math.ulp`: the value of the least significant bit of `x`.
///
/// # Errors
///
/// Never fails for a number.
pub fn ulp(x: f64) -> Result<f64> {
    if x.is_nan() {
        return Ok(identity::fresh(x));
    }
    let x = x.abs();
    if x.is_infinite() {
        return Ok(identity::fresh(x));
    }
    let up = libm::nextafter(x, f64::INFINITY);
    let r = if up.is_infinite() {
        x - libm::nextafter(x, f64::NEG_INFINITY)
    } else {
        up - x
    };
    Ok(identity::fresh(r))
}

/// `math.isclose`: whether `a` and `b` differ by no more than a relative or an
/// absolute tolerance. The tolerances default to 1e-9 and 0.
///
/// # Errors
///
/// Raises `ValueError` for a negative tolerance.
#[expect(clippy::float_cmp, reason = "equal floats are close at any tolerance")]
pub fn isclose(a: f64, b: f64, rel_tol: Option<f64>, abs_tol: Option<f64>) -> Result<bool> {
    let rel_tol = rel_tol.unwrap_or(1e-9);
    let abs_tol = abs_tol.unwrap_or(0.0);
    if rel_tol < 0.0 || abs_tol < 0.0 {
        return Err(raise!(ValueError, "tolerances must be non-negative"));
    }
    if a == b {
        return Ok(true);
    }
    // An infinity is close only to an equal value, and the relative test
    // would otherwise accept any finite difference from it.
    if a.is_infinite() || b.is_infinite() {
        return Ok(false);
    }
    let diff = (b - a).abs();
    Ok(diff <= (rel_tol * b).abs() || diff <= (rel_tol * a).abs() || diff <= abs_tol)
}

/// `math.isfinite`: whether `x` is neither an infinity nor a NaN.
///
/// # Errors
///
/// Never fails for a number.
pub fn isfinite(x: f64) -> Result<bool> {
    Ok(x.is_finite())
}

/// `math.isinf`: whether `x` is an infinity.
///
/// # Errors
///
/// Never fails for a number.
pub fn isinf(x: f64) -> Result<bool> {
    Ok(x.is_infinite())
}

/// `math.isnan`: whether `x` is a NaN.
///
/// # Errors
///
/// Never fails for a number.
pub fn isnan(x: f64) -> Result<bool> {
    Ok(x.is_nan())
}

/// `math.isnormal`: whether `x` is neither zero, subnormal, infinite nor NaN.
///
/// # Errors
///
/// Never fails for a number.
pub fn isnormal(x: f64) -> Result<bool> {
    Ok(x.is_normal())
}

/// `math.issubnormal`: whether `x` is nonzero and too small to be normal.
///
/// # Errors
///
/// Never fails for a number.
pub fn issubnormal(x: f64) -> Result<bool> {
    Ok(x.is_subnormal())
}

/// `math.signbit`: whether the sign bit of `x` is set, including for a
/// negative zero or NaN.
///
/// # Errors
///
/// Never fails for a number.
pub fn signbit(x: f64) -> Result<bool> {
    Ok(x.is_sign_negative())
}

/// `math.fmax`: the larger of `x` and `y`, ignoring a NaN operand.
///
/// # Errors
///
/// Never fails for numbers.
pub fn fmax(x: f64, y: f64) -> Result<f64> {
    Ok(identity::fresh(x.max(y)))
}

/// `math.fmin`: the smaller of `x` and `y`, ignoring a NaN operand.
///
/// # Errors
///
/// Never fails for numbers.
pub fn fmin(x: f64, y: f64) -> Result<f64> {
    Ok(identity::fresh(x.min(y)))
}

#[cfg(test)]
mod tests;
