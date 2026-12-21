//! Python's `<` for values whose order is total, and the builtins that use it.
//!
//! The transpiler only orders `int`, `bool` and `str` values, and tuples of
//! them with one type at each position, where `<` never raises and never
//! runs Python code, so any sequence of comparisons gives `CPython`'s result.
//! A `key` function runs Python code, once per value and in order, before
//! any comparison.

use std::cmp::Ordering;

use crate::{PyInt, PyList, Python, Result, RuntimeError, Value};

// Compare two values as Python's `<` and `==` order them. Tuples are dict
// items, whose distinct keys decide the order before any value is compared,
// or keys whose elements are totally ordered.
fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Int(x), Value::Bool(y)) => x.cmp(&PyInt::from(i64::from(*y))),
        (Value::Bool(x), Value::Int(y)) => PyInt::from(i64::from(*x)).cmp(y),
        (Value::Tuple(x), Value::Tuple(y)) => {
            let (x, y) = (x.values(), y.values());
            x.iter()
                .zip(y)
                .map(|(a, b)| compare(a, b))
                .find(|order| order.is_ne())
                .unwrap_or_else(|| x.len().cmp(&y.len()))
        }
        (a, b) => unreachable!(
            "`{}` and `{}` have no total order",
            a.type_name(),
            b.type_name()
        ),
    }
}

/// Return the first smallest value, as `min` does.
///
/// # Errors
/// Raises a value error when `values` is empty.
pub fn min(values: impl IntoIterator<Item = Value>, python: Python) -> Result<Value> {
    first(values, Ordering::Less).ok_or_else(|| empty("min", python))
}

/// Return the first largest value, as `max` does.
///
/// # Errors
/// Raises a value error when `values` is empty.
pub fn max(values: impl IntoIterator<Item = Value>, python: Python) -> Result<Value> {
    first(values, Ordering::Greater).ok_or_else(|| empty("max", python))
}

/// Return the first smallest value, or `default` when there is none.
#[must_use]
pub fn min_or(values: impl IntoIterator<Item = Value>, default: Value) -> Value {
    first(values, Ordering::Less).unwrap_or(default)
}

/// Return the first largest value, or `default` when there is none.
#[must_use]
pub fn max_or(values: impl IntoIterator<Item = Value>, default: Value) -> Value {
    first(values, Ordering::Greater).unwrap_or(default)
}

// A later value replaces the best so far only when it orders strictly
// `toward` it, so the first of equal values wins.
fn first(values: impl IntoIterator<Item = Value>, toward: Ordering) -> Option<Value> {
    values.into_iter().reduce(|best, value| {
        if compare(&value, &best) == toward {
            value
        } else {
            best
        }
    })
}

/// Return the first value whose key is smallest, as `min` with `key` does.
///
/// # Errors
/// Raises what iterating or `key` raises, and a value error when `values` is empty.
pub fn min_by(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    python: Python,
) -> Result<Value> {
    first_by(values, key, Ordering::Less)?.ok_or_else(|| empty("min", python))
}

/// Return the first value whose key is largest, as `max` with `key` does.
///
/// # Errors
/// Raises what iterating or `key` raises, and a value error when `values` is empty.
pub fn max_by(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    python: Python,
) -> Result<Value> {
    first_by(values, key, Ordering::Greater)?.ok_or_else(|| empty("max", python))
}

/// Return the first value whose key is smallest, or `default` when there is
/// none.
///
/// # Errors
/// Raises what iterating or `key` raises.
pub fn min_by_or(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    default: Value,
) -> Result<Value> {
    Ok(first_by(values, key, Ordering::Less)?.unwrap_or(default))
}

/// Return the first value whose key is largest, or `default` when there is
/// none.
///
/// # Errors
/// Raises what iterating or `key` raises.
pub fn max_by_or(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    default: Value,
) -> Result<Value> {
    Ok(first_by(values, key, Ordering::Greater)?.unwrap_or(default))
}

// Compute each value's key as the value comes, so the key sees the
// iterable as it is then, and keep the first value whose key orders
// strictly `toward` the best so far.
fn first_by(
    values: impl IntoIterator<Item = Result<Value>>,
    mut key: impl FnMut(&Value) -> Result<Value>,
    toward: Ordering,
) -> Result<Option<Value>> {
    let mut best: Option<(Value, Value)> = None;
    for value in values {
        let value = value?;
        let found = key(&value)?;
        if best
            .as_ref()
            .is_none_or(|(best, _)| compare(&found, best) == toward)
        {
            best = Some((found, value));
        }
    }
    Ok(best.map(|(_, value)| value))
}

/// Return a new list of the values in order, as `sorted` does. Equal values
/// keep their order, in reverse too.
#[must_use]
pub fn sorted(values: impl IntoIterator<Item = Value>, reverse: bool) -> PyList {
    let mut values: Vec<Value> = values.into_iter().collect();
    sort(&mut values, reverse);
    PyList::new(values)
}

/// Return a new list of the values in the order of their keys, as `sorted`
/// with `key` does. Values with equal keys keep their order, in reverse too.
///
/// # Errors
/// Raises what `key` raises.
pub fn sorted_by(
    values: impl IntoIterator<Item = Value>,
    reverse: bool,
    key: impl FnMut(&Value) -> Result<Value>,
) -> Result<PyList> {
    let mut values: Vec<Value> = values.into_iter().collect();
    sort_by(&mut values, reverse, key)?;
    Ok(PyList::new(values))
}

// Compute every key, in order, before comparing any. A key that raises
// leaves the values as they were.
pub(crate) fn sort_by(
    values: &mut Vec<Value>,
    reverse: bool,
    key: impl FnMut(&Value) -> Result<Value>,
) -> Result<()> {
    let keys = values.iter().map(key).collect::<Result<Vec<_>>>()?;
    let mut keyed = keys.into_iter().zip(values.drain(..)).collect::<Vec<_>>();
    if reverse {
        keyed.sort_by(|(a, _), (b, _)| compare(b, a));
    } else {
        keyed.sort_by(|(a, _), (b, _)| compare(a, b));
    }
    values.extend(keyed.into_iter().map(|(_, value)| value));
    Ok(())
}

pub(crate) fn sort(values: &mut [Value], reverse: bool) {
    if reverse {
        values.sort_by(|a, b| compare(b, a));
    } else {
        values.sort_by(compare);
    }
}

fn empty(name: &str, python: Python) -> RuntimeError {
    RuntimeError::owned(if python >= Python::V3_12 {
        format!("ValueError: {name}() iterable argument is empty")
    } else {
        format!("ValueError: {name}() arg is an empty sequence")
    })
}
