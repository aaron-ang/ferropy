use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{FromPrimitive, Pow, ToPrimitive};

use crate::{Exception, PyInt, PyNumber, Result, raise};

pub(crate) fn display(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    let mut buffer = ryu::Buffer::new();
    let text = buffer.format(value);
    if let Some((mantissa, exponent)) = text.split_once('e') {
        let exponent: i32 = exponent.parse().unwrap();
        format!("{mantissa}e{exponent:+03}")
    } else if let Some(digits) = text.trim_start_matches('-').strip_prefix("0.0000")
        && !digits.is_empty()
    {
        // Ryu switches to scientific notation one decade later than Python.
        let sign = if value.is_sign_negative() { "-" } else { "" };
        let (first, rest) = digits.split_at(1);
        let point = if rest.is_empty() { "" } else { "." };
        format!("{sign}{first}{point}{rest}e-05")
    } else {
        text.to_owned()
    }
}

// The caller rejects a zero divisor, whose message depends on the operator.
pub(crate) fn divmod(a: f64, b: f64) -> (f64, f64) {
    let mut r = a % b;
    let mut q = (a - r) / b;
    if r == 0.0 {
        r = 0.0_f64.copysign(b);
    } else if (r < 0.0) != (b < 0.0) {
        r += b;
        q -= 1.0;
    }
    // The subtraction can leave the quotient just below an integer.
    let floor = q.floor();
    let q = if q == 0.0 {
        0.0_f64.copysign(a / b)
    } else if q - floor > 0.5 {
        floor + 1.0
    } else {
        floor
    };
    (q, r)
}

fn nearest(n: &BigInt, d: &BigInt) -> BigInt {
    let (q, r) = n.div_mod_floor(d);
    let twice = r * 2;
    if twice > *d || (twice == *d && q.is_odd()) {
        q + 1
    } else {
        q
    }
}

/// Truncate a float toward zero, as `int` does, which is exact.
///
/// # Errors
/// Raises `ValueError` for NaN and `OverflowError` for an infinity.
pub(crate) fn truncate(value: f64) -> Result<PyInt> {
    if value.is_nan() {
        return Err(raise!(ValueError, "cannot convert float NaN to integer"));
    }
    if value.is_infinite() {
        return Err(raise!(
            OverflowError,
            "cannot convert float infinity to integer"
        ));
    }
    BigInt::from_f64(value.trunc())
        .map(PyInt::from)
        .ok_or(Exception::OVERFLOW)
}

pub(crate) fn round_integer(n: PyInt, digits: Option<PyInt>) -> PyInt {
    let Some(digits) = digits else {
        return n;
    };
    if digits >= PyInt::from(0) {
        return n;
    }
    let n = n.into_big();
    let Some(places) = digits
        .small()
        .map(i64::unsigned_abs)
        .filter(|&p| p <= n.bits())
    else {
        return 0.into();
    };
    let scale = BigInt::from(10).pow(places);
    (nearest(&n, &scale) * scale).into()
}

pub(crate) fn round(value: f64, digits: Option<PyInt>) -> Result<PyNumber> {
    let Some(digits) = digits else {
        if value.is_nan() {
            return Err(raise!(ValueError, "cannot convert float NaN to integer"));
        }
        let n = BigInt::from_f64(value.round_ties_even()).ok_or(Exception::OVERFLOW)?;
        return Ok(PyInt::from(n).into());
    };
    if !value.is_finite() || digits > 323.into() {
        return Ok(value.into());
    }
    if digits < (-308).into() {
        return Ok(0.0_f64.copysign(value).into());
    }
    let places = digits.small().ok_or(Exception::OVERFLOW)?;
    let scale = BigInt::from(10)
        .pow(u32::try_from(places.unsigned_abs()).map_err(|_| Exception::OVERFLOW)?);
    // Round the exact binary rational at the requested decimal place.
    let (n, d) = BigRational::from_float(value.abs())
        .ok_or(Exception::OVERFLOW)?
        .into_raw();
    let rounded = if places >= 0 {
        BigRational::new_raw(nearest(&(n * &scale), &d), scale)
    } else {
        BigRational::from_integer(nearest(&n, &(d * &scale)) * scale)
    };
    let result = rounded
        .to_f64()
        .filter(|f| f.is_finite())
        .ok_or(Exception::OVERFLOW)?;
    Ok(result.copysign(value).into())
}
