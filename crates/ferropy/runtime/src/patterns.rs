//! The tests that `match` patterns make on a subject.

use crate::{ExceptionKind, PyDict, PyList, PyNumber, Result, Value, raise};

/// Report whether the subject is the `bool` object `expected`, as `case True`
/// and `case False` test.
#[must_use]
pub fn is_bool(subject: &Value, expected: bool) -> bool {
    matches!(subject, Value::Bool(value) if *value == expected)
}

/// Report whether a number is the `bool` object `expected`.
#[must_use]
pub fn is_bool_number(subject: &PyNumber, expected: bool) -> bool {
    matches!(subject, PyNumber::Bool(value) if *value == expected)
}

/// Report whether the subject equals a string.
///
/// # Errors
/// Raises what an `__eq__` of the subject raises.
pub fn is_str(subject: &Value, expected: &str) -> Result<bool> {
    match subject {
        Value::Str(value) => Ok(value == expected),
        Value::Object(_) => subject.equals(&Value::Str(expected.to_owned())),
        _ => Ok(false),
    }
}

/// The attribute that `read` reads, or `None` if the object has none.
///
/// # Errors
/// Raises what `read` raises, other than `AttributeError`.
pub fn attribute<T>(read: impl FnOnce() -> Result<T>) -> Result<Option<T>> {
    match read() {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind().is(ExceptionKind::AttributeError) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The items of a list or tuple of `N` items.
#[must_use]
pub fn sequence<const N: usize>(subject: &Value) -> Option<[Value; N]> {
    items(subject, |items| {
        <&[Value; N]>::try_from(items).ok().cloned()
    })
}

/// The first `B` and last `A` items of a list or tuple that has as many.
#[must_use]
pub fn ends<const B: usize, const A: usize>(subject: &Value) -> Option<([Value; B], [Value; A])> {
    items(subject, |items| {
        let (before, rest) = items.split_first_chunk()?;
        Some((before.clone(), rest.last_chunk()?.clone()))
    })
}

/// The first `B` and last `A` items of a list or tuple that has as many, and
/// a list of the items between them.
#[must_use]
pub fn starred<const B: usize, const A: usize>(
    subject: &Value,
) -> Option<([Value; B], PyList, [Value; A])> {
    items(subject, |items| {
        let (before, rest) = items.split_first_chunk()?;
        let (between, after) = rest.split_last_chunk()?;
        Some((before.clone(), PyList::new(between.to_vec()), after.clone()))
    })
}

/// The values that a dict has for all of `keys`.
///
/// # Errors
/// Raises a value error when two of the keys are equal.
pub fn mapping<const N: usize>(subject: &Value, keys: &[Value; N]) -> Result<Option<[Value; N]>> {
    let Value::Dict(dict) = subject else {
        return Ok(None);
    };
    if dict.len() < N {
        return Ok(None);
    }
    let mut values = [const { Value::None }; N];
    for (index, key) in keys.iter().enumerate() {
        for earlier in &keys[..index] {
            if earlier.equals(key)? {
                return Err(raise!(
                    ValueError,
                    "mapping pattern checks duplicate key ({})",
                    key.repr()?
                ));
            }
        }
        let Some(value) = dict.find(key.clone())? else {
            return Ok(None);
        };
        values[index] = value;
    }
    Ok(Some(values))
}

/// A copy of a dict without `keys`, which it has.
///
/// # Errors
/// Raises a type error for a subject other than a dict.
pub fn rest(subject: &Value, keys: &[Value]) -> Result<PyDict> {
    let rest = PyDict::new();
    rest.update(&subject.clone().dict()?)?;
    for key in keys {
        rest.delete(key.clone())?;
    }
    Ok(rest)
}

fn items<T>(subject: &Value, read: impl FnOnce(&[Value]) -> Option<T>) -> Option<T> {
    match subject {
        Value::List(list) => read(&list.items()),
        Value::Tuple(tuple) => read(tuple.values()),
        _ => None,
    }
}
