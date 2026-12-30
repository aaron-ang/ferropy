//! The translation table of `str.translate` and `str.maketrans`. A table maps
//! code points to code points, strings, or `None`, which deletes the code
//! point.

use crate::{ExceptionKind, PyDict, PyInt, Result, Value, raise};

// The code point an integer names, or `None` outside the code point range.
// A surrogate is in range but has no `char`.
fn code_point(n: &PyInt) -> Option<u32> {
    n.small()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n <= 0x10_ffff)
}

// The key a code point has in a table.
fn key(c: char) -> Value {
    Value::Int(integer(c))
}

fn integer(c: char) -> PyInt {
    i64::from(u32::from(c)).into()
}

// The integer key of a `maketrans` dict entry: a code point, or the one
// character of a string.
fn table_key(key: &Value) -> Result<Value> {
    match key {
        Value::Int(_) | Value::Bool(_) => Ok(key.clone()),
        Value::Str(text) => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok(self::key(c)),
                _ => Err(raise!(
                    ValueError,
                    "string keys in translate table must be of length 1"
                )),
            }
        }
        _ => Err(raise!(
            TypeError,
            "keys in translate table must be strings or integers"
        )),
    }
}

/// Translate each code point through `table`, as `str.translate` does. A code
/// point that the table has no key for is kept.
///
/// # Errors
/// Raises a value error for a mapped code point outside the code point range
/// or a surrogate, which a string cannot hold, and a type error for a mapped
/// value that is not an integer, `None` or a string.
pub fn translate(value: &str, table: &PyDict) -> Result<String> {
    replaced(value, |c| table.find(key(c)))
}

/// Translate each code point through `item`, which reads an entry of a table
/// that is not a dict. A code point whose entry raises a lookup error is kept.
///
/// # Errors
/// Raises the errors that [`translate`] does, and any other error that `item`
/// raises.
pub fn translate_with(value: &str, item: impl Fn(PyInt) -> Result<Value>) -> Result<String> {
    replaced(value, |c| match item(integer(c)) {
        Err(error) if error.is(ExceptionKind::LookupError) => Ok(None),
        entry => entry.map(Some),
    })
}

fn replaced(value: &str, entry: impl Fn(char) -> Result<Option<Value>>) -> Result<String> {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        let Some(entry) = entry(c)? else {
            out.push(c);
            continue;
        };
        match entry {
            Value::None => {}
            Value::Bool(b) => out.push(char::from(u8::from(b))),
            Value::Int(n) => {
                let Some(target) = code_point(&n) else {
                    return Err(raise!(
                        ValueError,
                        "character mapping must be in range(0x110000)"
                    ));
                };
                let target = char::from_u32(target).ok_or_else(|| {
                    raise!(ValueError, "lone surrogate code points are not supported")
                })?;
                out.push(target);
            }
            Value::Str(text) => out.push_str(&text),
            _ => {
                return Err(raise!(
                    TypeError,
                    "character mapping must return integer, None or str"
                ));
            }
        }
    }
    Ok(out)
}

/// Build the table that `str.maketrans` returns for one dict, whose keys are
/// code points or one-character strings.
///
/// # Errors
/// Raises a value error for a string key that is not one character, and a
/// type error for a key that is neither a string nor an integer.
pub fn maketrans_dict(dict: &PyDict) -> Result<PyDict> {
    let pairs = dict
        .pairs()
        .into_iter()
        .map(|(key, value)| Ok((table_key(&key)?, value)))
        .collect::<Result<Vec<_>>>()?;
    PyDict::from_pairs(pairs)
}

/// Build the table that `str.maketrans` returns for two strings of equal
/// length, and an optional string whose code points map to `None`.
///
/// # Errors
/// Raises a value error when the first two strings differ in length.
pub fn maketrans_strings(from: &str, to: &str, delete: Option<&str>) -> Result<PyDict> {
    if from.chars().count() != to.chars().count() {
        return Err(raise!(
            ValueError,
            "the first two maketrans arguments must have equal length"
        ));
    }
    let mut pairs = from
        .chars()
        .zip(to.chars())
        .map(|(from, to)| (key(from), key(to)))
        .collect::<Vec<_>>();
    pairs.extend(
        delete
            .unwrap_or_default()
            .chars()
            .map(|c| (key(c), Value::None)),
    );
    PyDict::from_pairs(pairs)
}
