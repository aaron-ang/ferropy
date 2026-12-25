//! The builtins that order values with Python's `<` and `>`.
//!
//! `min` and `max` compare each value with the best so far, as `CPython`
//! does. Sorting compares by a total order that matches `<` wherever `<` is
//! total and raises nothing, because Rust's sort may panic on any other
//! order, and raises the first error that `<` would have raised. The order
//! of values that `<` leaves unordered, such as NaN, is unspecified. A `key`
//! function runs Python code, once per value and in order, before any
//! comparison.

use std::cmp::Ordering;

use crate::compare::{self, Order};
use crate::{PyList, PyNumber, Python, Result, RuntimeError, Value, identity};

/// Return the first smallest value, as `min` does.
///
/// # Errors
/// Raises a type error for values that `<` does not order, and a value error
/// when `values` is empty.
pub fn min(values: impl IntoIterator<Item = Value>, python: Python) -> Result<Value> {
    first(values, Order::Lt)?.ok_or_else(|| empty("min", python))
}

/// Return the first largest value, as `max` does.
///
/// # Errors
/// Raises a type error for values that `>` does not order, and a value error
/// when `values` is empty.
pub fn max(values: impl IntoIterator<Item = Value>, python: Python) -> Result<Value> {
    first(values, Order::Gt)?.ok_or_else(|| empty("max", python))
}

/// Return the first smallest value, or `default` when there is none.
///
/// # Errors
/// Raises a type error for values that `<` does not order.
pub fn min_or(values: impl IntoIterator<Item = Value>, default: Value) -> Result<Value> {
    Ok(first(values, Order::Lt)?.unwrap_or(default))
}

/// Return the first largest value, or `default` when there is none.
///
/// # Errors
/// Raises a type error for values that `>` does not order.
pub fn max_or(values: impl IntoIterator<Item = Value>, default: Value) -> Result<Value> {
    Ok(first(values, Order::Gt)?.unwrap_or(default))
}

// A later value replaces the best so far only when it orders strictly
// `toward` it, so the first of equal values wins.
fn first(values: impl IntoIterator<Item = Value>, toward: Order) -> Result<Option<Value>> {
    let mut best = None;
    for value in values {
        best = match best {
            Some(best) if !compare::order(&value, &best, toward)? => Some(best),
            _ => Some(value),
        };
    }
    Ok(best)
}

/// Return the first value whose key is smallest, as `min` with `key` does.
///
/// # Errors
/// Raises what iterating or `key` raises, a type error for keys that the
/// comparison does not order, and a value error when `values` is empty.
pub fn min_by(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    python: Python,
) -> Result<Value> {
    first_by(values, key, Order::Lt)?.ok_or_else(|| empty("min", python))
}

/// Return the first value whose key is largest, as `max` with `key` does.
///
/// # Errors
/// Raises what iterating or `key` raises, a type error for keys that the
/// comparison does not order, and a value error when `values` is empty.
pub fn max_by(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    python: Python,
) -> Result<Value> {
    first_by(values, key, Order::Gt)?.ok_or_else(|| empty("max", python))
}

/// Return the first value whose key is smallest, or `default` when there is
/// none.
///
/// # Errors
/// Raises what iterating or `key` raises, and a type error for keys that the
/// comparison does not order.
pub fn min_by_or(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    default: Value,
) -> Result<Value> {
    Ok(first_by(values, key, Order::Lt)?.unwrap_or(default))
}

/// Return the first value whose key is largest, or `default` when there is
/// none.
///
/// # Errors
/// Raises what iterating or `key` raises, and a type error for keys that the
/// comparison does not order.
pub fn max_by_or(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    default: Value,
) -> Result<Value> {
    Ok(first_by(values, key, Order::Gt)?.unwrap_or(default))
}

// Compute each value's key as the value comes, so the key sees the
// iterable as it is then, and keep the first value whose key orders
// strictly `toward` the best so far.
fn first_by(
    values: impl IntoIterator<Item = Result<Value>>,
    mut key: impl FnMut(&Value) -> Result<Value>,
    toward: Order,
) -> Result<Option<Value>> {
    let mut best: Option<(Value, Value)> = None;
    for value in values {
        let value = value?;
        let found = key(&value)?;
        best = match best {
            Some((best, kept)) if !compare::order(&found, &best, toward)? => Some((best, kept)),
            _ => Some((found, value)),
        };
    }
    Ok(best.map(|(_, value)| value))
}

/// Return a new list of the values in order, as `sorted` does. Equal values
/// keep their order, in reverse too.
///
/// # Errors
/// Raises a type error for values that `<` does not order.
pub fn sorted(values: impl IntoIterator<Item = Value>, reverse: bool) -> Result<PyList> {
    let mut values: Vec<Value> = values.into_iter().collect();
    sort(&mut values, reverse)?;
    Ok(PyList::new(values))
}

/// Return a new list of the values in the order of their keys, as `sorted`
/// with `key` does. Values with equal keys keep their order, in reverse too.
///
/// # Errors
/// Raises what `key` raises, and a type error for keys that `<` does not
/// order.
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
    let mut error = None;
    if reverse {
        keyed.sort_by(|(a, _), (b, _)| total(b, a, &mut error));
    } else {
        keyed.sort_by(|(a, _), (b, _)| total(a, b, &mut error));
    }
    values.extend(keyed.into_iter().map(|(_, value)| value));
    error.map_or(Ok(()), Err)
}

pub(crate) fn sort(values: &mut [Value], reverse: bool) -> Result<()> {
    let mut error = None;
    if reverse {
        values.sort_by(|a, b| total(b, a, &mut error));
    } else {
        values.sort_by(|a, b| total(a, b, &mut error));
    }
    error.map_or(Ok(()), Err)
}

// Order two values as `<` does where it is total and raises nothing. A NaN
// orders after every other number, and NaNs order by their identity, so a
// NaN equals only itself, as container comparisons treat it. Values that
// `<` does not compare order by kind, and record the first error.
fn total(a: &Value, b: &Value, error: &mut Option<RuntimeError>) -> Ordering {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::List(x), Value::List(y)) => lexicographic(&x.items(), &y.items(), error),
        (Value::Tuple(x), Value::Tuple(y)) => lexicographic(x.values(), y.values(), error),
        (Value::Float(x), Value::Float(y)) if x.is_nan() && y.is_nan() => {
            x.to_bits().cmp(&y.to_bits())
        }
        _ => {
            if let (Some(x), Some(y)) = (real(a), real(b)) {
                return x
                    .partial_cmp(&y)
                    .unwrap_or_else(|| is_nan(a).cmp(&is_nan(b)));
            }
            if error.is_none() {
                *error = compare::order(a, b, Order::Lt).err();
            }
            kind(a).cmp(kind(b))
        }
    }
}

// Compare elements in turn, as `<` on lists and tuples does, then lengths.
// A NaN without an identity is never the same object as another, so `<` on
// containers stops at elements that hold one.
fn lexicographic(x: &[Value], y: &[Value], error: &mut Option<RuntimeError>) -> Ordering {
    for (a, b) in x.iter().zip(y) {
        let order = total(a, b, error);
        if order.is_ne() || anonymous_nan(a) {
            return order;
        }
    }
    x.len().cmp(&y.len())
}

// A number that `<` compares with other such numbers.
fn real(value: &Value) -> Option<PyNumber> {
    value
        .as_number()
        .filter(|number| !matches!(number, PyNumber::Complex(_)))
}

fn is_nan(value: &Value) -> bool {
    matches!(value, Value::Float(f) if f.is_nan())
}

fn anonymous_nan(value: &Value) -> bool {
    match value {
        Value::Float(f) => !identity::same(*f, *f),
        Value::List(list) => list.items().iter().any(anonymous_nan),
        Value::Tuple(tuple) => tuple.values().iter().any(anonymous_nan),
        _ => false,
    }
}

// Group values whose order `total` decides by their contents, and tell
// other kinds apart.
fn kind(value: &Value) -> &'static str {
    if real(value).is_some() {
        ""
    } else {
        value.type_name()
    }
}

fn empty(name: &str, python: Python) -> RuntimeError {
    RuntimeError::owned(if python >= Python::V3_12 {
        format!("ValueError: {name}() iterable argument is empty")
    } else {
        format!("ValueError: {name}() arg is an empty sequence")
    })
}
