//! The sums and products of `math`: `fsum`, which is exactly rounded, `sumprod`,
//! and `prod`. Each keeps the exact integer and extended-precision stages of
//! `CPython`, and falls back to the Python operators for the rest.

use std::mem;

use crate::conversion::Real;
use crate::{Op, PyInt, Python, Result, Source, Value, identity, object, raise, strings};

/// `math.fsum`: the sum of the values, rounded once from the exact total.
///
/// # Errors
///
/// Raises `OverflowError` when a partial sum overflows, and `ValueError` when
/// infinities of both signs meet. Raises what conversion and iteration raise.
pub fn fsum(values: Source) -> Result<f64> {
    // The partials are non-overlapping floats, from smallest to largest, whose
    // sum is the exact total of the values so far.
    let mut partials: Vec<f64> = Vec::new();
    let mut special_sum = 0.0;
    let mut infinite_sum: f64 = 0.0;
    for item in values.start()? {
        let item = Real::real(&item?)?;
        let mut x = item;
        let mut kept = 0;
        for j in 0..partials.len() {
            let mut y = partials[j];
            if x.abs() < y.abs() {
                mem::swap(&mut x, &mut y);
            }
            let hi = x + y;
            let low = y - (hi - x);
            if low != 0.0 {
                partials[kept] = low;
                kept += 1;
            }
            x = hi;
        }
        partials.truncate(kept);
        if x != 0.0 {
            if x.is_finite() {
                partials.push(x);
            } else {
                // The sum overflowed, or a special value arrived.
                if item.is_finite() {
                    return Err(raise!(OverflowError, "intermediate overflow in fsum"));
                }
                if item.is_infinite() {
                    infinite_sum += item;
                }
                special_sum += item;
                partials.clear();
            }
        }
    }
    if special_sum != 0.0 {
        if infinite_sum.is_nan() {
            return Err(raise!(ValueError, "-inf + inf in fsum"));
        }
        return Ok(identity::fresh(special_sum));
    }
    Ok(identity::fresh(round_partials(&partials)))
}

// The total of the partials, rounded to the nearest float with ties corrected
// by the remaining partials, so that the result does not depend on the order.
#[expect(
    clippy::float_cmp,
    reason = "the tie check is exact: a rounding error is zero only when the sum is exact"
)]
fn round_partials(partials: &[f64]) -> f64 {
    let Some((&last, rest)) = partials.split_last() else {
        return 0.0;
    };
    let mut hi = last;
    let mut lo = 0.0;
    let mut remaining = rest;
    while let Some((&y, below)) = remaining.split_last() {
        let x = hi;
        remaining = below;
        hi = x + y;
        lo = y - (hi - x);
        if lo != 0.0 {
            break;
        }
    }
    if let Some(&next) = remaining.last()
        && ((lo < 0.0 && next < 0.0) || (lo > 0.0 && next > 0.0))
    {
        let y = lo * 2.0;
        let x = hi + y;
        if y == x - hi {
            hi = x;
        }
    }
    hi
}

/// `math.sumprod`: the sum of the products of the paired items of `p` and `q`.
///
/// # Errors
///
/// Raises `ValueError` when the inputs differ in length, and the errors of
/// the operators and iteration.
pub fn sumprod(p: Source, q: Source, python: Python) -> Result<Value> {
    let mut p = p.start()?;
    let mut q = q.start()?;
    let mut total = Value::Int(PyInt::from(0));
    let mut int_total = IntTotal::default();
    let mut float_total = FloatTotal::default();
    loop {
        let a = p.next().transpose()?;
        let b = q.next().transpose()?;
        if a.is_some() != b.is_some() {
            return Err(raise!(ValueError, "Inputs are not the same length"));
        }
        let pair = a.zip(b);
        if int_total.enabled {
            let sum = pair.as_ref().and_then(|(a, b)| int_total.add(a, b));
            if sum.is_some() {
                continue;
            }
            int_total.enabled = false;
            if let Some(sum) = int_total.flush() {
                total = arithmetic(Op::Add, &total, &sum, python)?;
            }
        }
        if float_total.enabled {
            let product = pair.as_ref().and_then(|(a, b)| float_operands(a, b));
            if let Some((x, y)) = product {
                let next = float_total.total.fused(x, y);
                if next.hi.is_finite() {
                    float_total.total = next;
                    float_total.used = true;
                    continue;
                }
            }
            float_total.enabled = false;
            if let Some(sum) = float_total.flush() {
                total = arithmetic(Op::Add, &total, &sum, python)?;
            }
        }
        let Some((a, b)) = pair else {
            return Ok(total);
        };
        let term = arithmetic(Op::Mul, &a, &b, python)?;
        total = arithmetic(Op::Add, &total, &term, python)?;
    }
}

// The exact integer stage: products and sums of machine integers, which
// stop at the first one that overflows or is not an `int`.
struct IntTotal {
    enabled: bool,
    total: i64,
    used: bool,
}

impl Default for IntTotal {
    fn default() -> Self {
        Self {
            enabled: true,
            total: 0,
            used: false,
        }
    }
}

impl IntTotal {
    // Add the product of `a` and `b`, or return `None` when this stage stops.
    // A `bool` is not an exact `int` here, as `CPython` checks it.
    fn add(&mut self, a: &Value, b: &Value) -> Option<()> {
        let (Value::Int(a), Value::Int(b)) = (a, b) else {
            return None;
        };
        let product = a.small()?.checked_mul(b.small()?)?;
        self.total = self.total.checked_add(product)?;
        self.used = true;
        Some(())
    }

    fn flush(&mut self) -> Option<Value> {
        let total = mem::take(&mut self.total);
        let used = mem::take(&mut self.used);
        used.then(|| Value::Int(total.into()))
    }
}

// The float stage: products in triple length, which stops at the first pair
// that is not a float with a float or an integer in the float range, or when
// the total overflows.
struct FloatTotal {
    enabled: bool,
    total: Triple,
    used: bool,
}

impl Default for FloatTotal {
    fn default() -> Self {
        Self {
            enabled: true,
            total: Triple::default(),
            used: false,
        }
    }
}

impl FloatTotal {
    fn flush(&mut self) -> Option<Value> {
        let total = mem::take(&mut self.total);
        let used = mem::take(&mut self.used);
        used.then(|| Value::Float(identity::fresh(total.value())))
    }
}

// The operands of a product that the float stage adds: a float with a float,
// or with an integer that converts to a float.
fn float_operands(a: &Value, b: &Value) -> Option<(f64, f64)> {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => Some((*x, *y)),
        (Value::Float(x), Value::Int(n)) => n.float().ok().map(|y| (*x, y)),
        (Value::Float(x), Value::Bool(y)) => Some((*x, f64::from(*y))),
        (Value::Int(n), Value::Float(y)) => n.float().ok().map(|x| (x, *y)),
        (Value::Bool(x), Value::Float(y)) => Some((f64::from(*x), *y)),
        _ => None,
    }
}

// A sum held as three floats, whose exact value is their sum.
#[derive(Clone, Copy, Default)]
struct Triple {
    hi: f64,
    lo: f64,
    tiny: f64,
}

impl Triple {
    // The total plus the product `x * y`, with the error of every step kept.
    fn fused(self, x: f64, y: f64) -> Self {
        let (product, product_low) = dl_mul(x, y);
        let (sum, sum_low) = dl_sum(self.hi, product);
        let (rest, rest_low) = dl_sum(self.lo, product_low);
        let (lo, lo_low) = dl_sum(rest, sum_low);
        Self {
            hi: sum,
            lo,
            tiny: self.tiny + rest_low + lo_low,
        }
    }

    fn value(self) -> f64 {
        let (hi, low) = dl_sum(self.lo, self.hi);
        self.tiny + low + hi
    }
}

// The exact product of two floats as a sum of two floats, from `fma`.
pub(super) fn dl_mul(x: f64, y: f64) -> (f64, f64) {
    let z = x * y;
    (z, x.mul_add(y, -z))
}

// The exact sum of two floats as a sum of two floats, which needs `|a| >= |b|`
// to be exact in this form.
pub(super) fn dl_fast_sum(a: f64, b: f64) -> (f64, f64) {
    let x = a + b;
    (x, (a - x) + b)
}

// The exact sum of two floats as a sum of two floats, in either order.
pub(super) fn dl_sum(a: f64, b: f64) -> (f64, f64) {
    let x = a + b;
    let z = x - a;
    (x, (a - (x - z)) + (b - z))
}

/// `math.prod`: the product of the values, from `start` (an integer 1 when
/// there is none), with the Python operators.
///
/// # Errors
///
/// Raises `TypeError` for operands that the operators do not multiply, and
/// the errors of the operators and iteration.
pub fn prod(values: Source, start: Option<Value>, python: Python) -> Result<Value> {
    let mut result = start.unwrap_or(Value::Int(PyInt::from(1)));
    for item in values.start()? {
        result = arithmetic(Op::Mul, &result, &item?, python)?;
    }
    Ok(result)
}

// One binary operator on values: numbers use the numeric operators, and a
// sequence repeats for an integer on either side of `*`.
fn arithmetic(op: Op, left: &Value, right: &Value, python: Python) -> Result<Value> {
    if let (Some(a), Some(b)) = (number(left), number(right)) {
        return Ok(a.binary(op, b, python)?.into());
    }
    if matches!(op, Op::Mul) {
        let repeated = match (repeats(left), repeats(right)) {
            (true, _) => Real::index(right)?.map(|count| repeat(left, &count)),
            (_, true) => Real::index(left)?.map(|count| repeat(right, &count)),
            _ => None,
        };
        if let Some(repeated) = repeated {
            return repeated;
        }
    }
    let symbol = match op {
        Op::Add => "+",
        _ => "*",
    };
    object::unsupported_operands(symbol, left.type_name(), right.type_name())
}

fn number(value: &Value) -> Option<crate::PyNumber> {
    value.as_number()
}

fn repeats(value: &Value) -> bool {
    matches!(
        value,
        Value::List(_) | Value::Tuple(_) | Value::Str(_) | Value::Bytes(_)
    )
}

fn repeat(sequence: &Value, count: &PyInt) -> Result<Value> {
    match sequence {
        Value::List(list) => list.repeat(count).map(Value::List),
        Value::Tuple(tuple) => tuple.repeat(count).map(Value::Tuple),
        Value::Str(text) => strings::repeat(text, count).map(Value::Str),
        Value::Bytes(bytes) => bytes.repeat(count).map(Value::Bytes),
        _ => unreachable!("only a sequence repeats"),
    }
}

#[cfg(test)]
mod tests;
