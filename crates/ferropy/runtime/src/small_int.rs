//! Exact arithmetic on signed 64-bit operands shared by both integer backends.
//! On `None`, the caller promotes the operands or reports a Python exception.

use num_integer::Integer;

/// Python's floor quotient and remainder when both fit.
#[inline]
#[must_use]
pub fn divmod(x: i64, y: i64) -> Option<(i64, i64)> {
    if y == 0 || (x, y) == (i64::MIN, -1) {
        return None;
    }
    Some(x.div_mod_floor(&y))
}

/// Python's floor quotient when it fits.
#[inline]
#[must_use]
pub fn floor_div(x: i64, y: i64) -> Option<i64> {
    divmod(x, y).map(|(q, _)| q)
}

/// Python's remainder, with the divisor's sign.
#[inline]
#[must_use]
pub fn modulo(x: i64, y: i64) -> Option<i64> {
    if y == 0 {
        return None;
    }
    // MIN % -1 has remainder zero despite quotient overflow. A nonzero
    // remainder with the wrong sign needs one addition of the divisor.
    let r = x.wrapping_rem(y);
    Some(if r != 0 && (r < 0) != (y < 0) {
        r + y
    } else {
        r
    })
}

/// Divide with a single rounding when both operands convert exactly to doubles.
#[inline]
#[must_use]
pub fn true_div(x: i64, y: i64) -> Option<f64> {
    const EXACT: u64 = 1 << f64::MANTISSA_DIGITS;
    if y == 0 || x.unsigned_abs() > EXACT || y.unsigned_abs() > EXACT {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "both values are exact doubles")]
    Some(x as f64 / y as f64)
}
