//! The rounding functions of `math`, which also call an object's `__floor__`,
//! `__ceil__` and `__trunc__` methods.

use crate::conversion::Real;
use crate::{PyInt, PyNumber, Result, Value, float, raise};

/// `math.floor` of a number: the largest integer that is at most `x`. Any
/// size of float converts exactly.
///
/// # Errors
///
/// Raises `ValueError` for NaN and `OverflowError` for an infinity.
pub fn floor(number: PyNumber) -> Result<PyInt> {
    match number {
        PyNumber::Bool(b) => Ok(PyInt::from(i64::from(b))),
        PyNumber::Int(n) => Ok(n),
        other => float::truncate(Real::real(&other)?.floor()),
    }
}

/// `math.ceil` of a number: the smallest integer that is at least `x`. Any
/// size of float converts exactly.
///
/// # Errors
///
/// Raises `ValueError` for NaN and `OverflowError` for an infinity.
pub fn ceil(number: PyNumber) -> Result<PyInt> {
    match number {
        PyNumber::Bool(b) => Ok(PyInt::from(i64::from(b))),
        PyNumber::Int(n) => Ok(n),
        other => float::truncate(Real::real(&other)?.ceil()),
    }
}

/// `math.trunc` of a number: the integer nearest to `x` toward zero.
///
/// # Errors
///
/// Raises `ValueError` for NaN and `OverflowError` for an infinity.
pub fn trunc(number: PyNumber) -> Result<PyInt> {
    match number {
        PyNumber::Bool(b) => Ok(PyInt::from(i64::from(b))),
        PyNumber::Int(n) => Ok(n),
        PyNumber::Float(f) => float::truncate(f),
        PyNumber::Complex(_) => Err(no_trunc("complex")),
    }
}

/// `math.floor` of any value: an object's `__floor__` answers when its class
/// has one, and otherwise the value's real number is floored.
///
/// # Errors
///
/// Raises what `__floor__` raises, `TypeError` for a value that is not real,
/// and the errors of [`floor`].
pub fn floor_value(value: &Value) -> Result<Value> {
    if let Value::Object(object) = value
        && let Some(result) = object.floor()?
    {
        return Ok(result);
    }
    Ok(Value::Int(floor(real_number(value)?)?))
}

/// `math.ceil` of any value, as [`floor_value`] floors one.
///
/// # Errors
///
/// Raises what `__ceil__` raises, `TypeError` for a value that is not real,
/// and the errors of [`ceil`].
pub fn ceil_value(value: &Value) -> Result<Value> {
    if let Value::Object(object) = value
        && let Some(result) = object.ceil()?
    {
        return Ok(result);
    }
    Ok(Value::Int(ceil(real_number(value)?)?))
}

/// `math.trunc` of any value. Only an integer, a float, a boolean or an object
/// whose class defines `__trunc__` has a truncation.
///
/// # Errors
///
/// Raises what `__trunc__` raises, `TypeError` for a value without a
/// truncation, and the errors of [`trunc`].
pub fn trunc_value(value: &Value) -> Result<Value> {
    let number = match value {
        Value::Object(object) => {
            return match object.trunc()? {
                Some(result) => Ok(result),
                None => Err(no_trunc(object.class().name)),
            };
        }
        Value::Bool(b) => PyNumber::Bool(*b),
        Value::Int(n) => PyNumber::Int(n.clone()),
        Value::Float(f) => PyNumber::Float(*f),
        other => return Err(no_trunc(other.type_name())),
    };
    Ok(Value::Int(trunc(number)?))
}

// The number that a value stands for, where a value that is not a number must
// convert to a float.
fn real_number(value: &Value) -> Result<PyNumber> {
    match value.as_number() {
        Some(number) => Ok(number),
        None => Ok(PyNumber::Float(Real::real(value)?)),
    }
}

fn no_trunc(class: &str) -> crate::Exception {
    raise!(TypeError, "type {class} doesn't define __trunc__ method")
}

#[cfg(test)]
mod tests;
