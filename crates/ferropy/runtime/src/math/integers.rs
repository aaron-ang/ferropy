//! The integer functions of `math`: binomial coefficients, permutations,
//! factorials, greatest common divisors, least common multiples and integer
//! square roots.

use std::ffi::c_long;

use num_bigint::BigInt;
use num_integer::{Integer, Roots};
use num_traits::{Signed, Zero};

use crate::{Exception, PyInt, Result, format, raise};

// The largest count that `CPython` takes for `comb`, and for `perm` with `k`.
const MAX_COUNT: i64 = i64::MAX;

fn count_error(name: &str) -> Exception {
    raise!(ValueError, "{name} must be a non-negative integer")
}

fn count_too_large(name: &str) -> Exception {
    raise!(OverflowError, "{name} must not exceed {MAX_COUNT}")
}

/// `math.comb`: the number of ways to choose `k` of `n` items.
///
/// # Errors
///
/// Raises `ValueError` for a negative argument, and `OverflowError` when the
/// smaller of `k` and `n - k` is too large to count.
pub fn comb(n: &PyInt, k: &PyInt) -> Result<PyInt> {
    if *n < PyInt::from(0) {
        return Err(count_error("n"));
    }
    if *k < PyInt::from(0) {
        return Err(count_error("k"));
    }
    if k > n {
        return Ok(PyInt::from(0));
    }
    let low = if *k < n.clone() - k.clone() {
        k.clone()
    } else {
        n.clone() - k.clone()
    };
    let Some(low) = low.small() else {
        return Err(raise!(
            OverflowError,
            "min(n - k, k) must not exceed {MAX_COUNT}"
        ));
    };
    binomial(n, low.unsigned_abs())
}

// `n` choose `k` for `k <= n`, which is exact in machine words while the
// partial products fit, and otherwise divides a product of big integers.
fn binomial(n: &PyInt, k: u64) -> Result<PyInt> {
    if let Some(n) = n.small()
        && let Some(value) = small_binomial(n, k)
    {
        return Ok(PyInt::from(value));
    }
    let big = n.clone().into_big();
    let k_big = BigInt::from(k);
    let top = &big - &k_big + BigInt::from(1);
    reserve_bits(k, big.bits())?;
    let numerator = falling(&top, k);
    Ok((numerator / factorial_big(k)).into())
}

// `C(n, k)` one factor at a time, which is exact, while every product fits.
fn small_binomial(n: i64, k: u64) -> Option<i64> {
    let n = u128::try_from(n).ok()?;
    let mut value: u128 = 1;
    for i in 1..=u128::from(k) {
        value = value.checked_mul(n - (i - 1))? / i;
    }
    i64::try_from(value).ok()
}

/// `math.perm`: the number of ordered selections of `k` of `n` items, or the
/// factorial of `n` when `k` is absent.
///
/// # Errors
///
/// Raises `ValueError` for a negative argument, and `OverflowError` when `k`
/// is too large to count. Fails as [`factorial`] does without `k`.
pub fn perm(n: &PyInt, k: Option<&PyInt>) -> Result<PyInt> {
    let Some(k) = k else {
        return factorial(n);
    };
    if *n < PyInt::from(0) {
        return Err(count_error("n"));
    }
    if *k < PyInt::from(0) {
        return Err(count_error("k"));
    }
    if n < k {
        return Ok(PyInt::from(0));
    }
    let Some(k) = k.small() else {
        return Err(count_too_large("k"));
    };
    let k = k.unsigned_abs();
    if let Some(n) = n.small()
        && let Some(value) = small_perm(n, k)
    {
        return Ok(PyInt::from(value));
    }
    let big = n.clone().into_big();
    reserve_bits(k, big.bits())?;
    let lowest = &big - BigInt::from(k) + BigInt::from(1);
    Ok(falling(&lowest, k).into())
}

// `n * (n - 1) * ... * (n - k + 1)` while the product fits.
fn small_perm(n: i64, k: u64) -> Option<i64> {
    let n = i128::from(n);
    let mut value: i128 = 1;
    for i in 0..i128::from(k) {
        value = value.checked_mul(n - i)?;
    }
    i64::try_from(value).ok()
}

/// `math.factorial`: the product of the integers from 1 to `n`.
///
/// # Errors
///
/// Raises `ValueError` for a negative `n`, and `OverflowError` when `n` exceeds
/// the platform's C `long`. Raises `MemoryError` when the result cannot be held.
pub fn factorial(n: &PyInt) -> Result<PyInt> {
    let count = factorial_count(n)?;
    reserve_bits(count, BigInt::from(count).bits())?;
    Ok(factorial_big(count).into())
}

// The number of factors in the factorial of `n`. `CPython` reads it as a C
// `long`, which has 32 bits on Windows.
fn factorial_count(n: &PyInt) -> Result<u64> {
    if *n < PyInt::from(0) {
        return Err(raise!(
            ValueError,
            "factorial() not defined for negative values"
        ));
    }
    n.small()
        .filter(|count| c_long::try_from(*count).is_ok())
        .map(i64::unsigned_abs)
        .ok_or_else(|| {
            raise!(
                OverflowError,
                "factorial() argument should not exceed {}",
                c_long::MAX
            )
        })
}

// The factorial of `n` by halves, so that the products stay balanced.
fn factorial_big(n: u64) -> BigInt {
    falling(&BigInt::from(2), n.saturating_sub(1))
}

// `start * (start + 1) * ... * (start + count - 1)`, multiplied by halves.
fn falling(start: &BigInt, count: u64) -> BigInt {
    match count {
        0 => BigInt::from(1),
        1 => start.clone(),
        _ => {
            let half = count / 2;
            let low = falling(start, half);
            let high = falling(&(start + BigInt::from(half)), count - half);
            low * high
        }
    }
}

// Refuse a product whose result would need more bits than memory can give:
// each of the `count` factors has at most as many bits as `bits`.
fn reserve_bits(count: u64, bits: u64) -> Result<()> {
    let total = count.saturating_mul(bits.max(1));
    format::reserve(total / 8)
}

/// `math.gcd`: the greatest common divisor of the values, which is zero for no
/// values. The result is never negative.
///
/// # Errors
///
/// Never fails for integers.
pub fn gcd(values: &[PyInt]) -> Result<PyInt> {
    Ok(values
        .iter()
        .fold(PyInt::from(0), |acc, value| gcd_pair(&acc, value)))
}

fn gcd_pair(a: &PyInt, b: &PyInt) -> PyInt {
    if let (Some(x), Some(y)) = (a.small(), b.small())
        && let (Some(x), Some(y)) = (x.checked_abs(), y.checked_abs())
    {
        return PyInt::from(x.gcd(&y));
    }
    PyInt::from(a.clone().into_big().gcd(&b.clone().into_big()))
}

/// `math.lcm`: the least common multiple of the values, which is one for no
/// values. The result is zero when any value is zero, and never negative.
///
/// # Errors
///
/// Never fails for integers.
pub fn lcm(values: &[PyInt]) -> Result<PyInt> {
    Ok(values
        .iter()
        .fold(PyInt::from(1), |acc, value| lcm_pair(&acc, value)))
}

fn lcm_pair(a: &PyInt, b: &PyInt) -> PyInt {
    if a.is_zero() || b.is_zero() {
        return PyInt::from(0);
    }
    if let (Some(x), Some(y)) = (a.small(), b.small())
        && let (Some(x), Some(y)) = (x.checked_abs(), y.checked_abs())
        && let Some(value) = (x / x.gcd(&y)).checked_mul(y)
    {
        return PyInt::from(value);
    }
    PyInt::from(a.clone().into_big().lcm(&b.clone().into_big()).abs())
}

/// `math.isqrt`: the integer square root of `n`, which is the largest integer
/// whose square is at most `n`.
///
/// # Errors
///
/// Raises `ValueError` for a negative `n`.
pub fn isqrt(n: &PyInt) -> Result<PyInt> {
    if *n < PyInt::from(0) {
        return Err(raise!(ValueError, "isqrt() argument must be nonnegative"));
    }
    if let Some(value) = n.small().and_then(|value| u64::try_from(value).ok()) {
        return Ok(PyInt::from(i64::try_from(value.sqrt()).unwrap_or(i64::MAX)));
    }
    let root = n.clone().into_big().sqrt();
    Ok(root.into())
}

#[cfg(test)]
mod tests;
