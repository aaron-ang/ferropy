//! Python's `<` for values whose order is total, and the builtins that use it.
//!
//! The transpiler only orders `int`, `bool` and `str` values, where `<` never
//! raises and never runs Python code, so any sequence of comparisons gives
//! `CPython`'s result.

use std::cmp::Ordering;

use crate::{PyInt, Python, Result, RuntimeError, Value};

// Compare two values as Python's `<` and `==` order them.
fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        _ => integer(a).cmp(&integer(b)),
    }
}

fn integer(value: &Value) -> PyInt {
    match value {
        Value::Bool(b) => PyInt::from(i64::from(*b)),
        Value::Int(n) => n.clone(),
        other => unreachable!("`{}` has no total order", other.type_name()),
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

fn empty(name: &str, python: Python) -> RuntimeError {
    RuntimeError::owned(if python >= Python::V3_12 {
        format!("ValueError: {name}() iterable argument is empty")
    } else {
        format!("ValueError: {name}() arg is an empty sequence")
    })
}
