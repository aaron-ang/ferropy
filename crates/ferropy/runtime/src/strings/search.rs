//! Methods that find, count and test parts of a string. Bounds count code
//! points, so they convert to byte offsets for the searches.

use std::slice;

use num_bigint::BigInt;

use crate::{Exception, ExceptionKind, PyInt, Result, Slice, Value, raise};

const MISSING: Exception = Exception::new(ExceptionKind::ValueError, "substring not found");

// The number of code points in `value`.
fn length(value: &str) -> usize {
    if value.is_ascii() {
        value.len()
    } else {
        value.chars().count()
    }
}

// The byte offset of code point `n`, or the end of `value` past its end.
fn offset(value: &str, n: usize) -> usize {
    if value.is_ascii() {
        n.min(value.len())
    } else {
        value
            .char_indices()
            .nth(n)
            .map_or(value.len(), |(at, _)| at)
    }
}

// The part of `value` that `within` selects, with the code point where it
// starts, or `None` where the bounds start after the end.
fn part(value: &str, within: Slice) -> Option<(&str, usize)> {
    if within.is_open() {
        return Some((value, 0));
    }
    let window = within.window(length(value))?;
    let range = offset(value, window.start)..offset(value, window.end);
    Some((&value[range], window.start))
}

// The code point where the first or last match in `part` starts, from
// `search`.
fn position(value: &str, within: Slice, search: impl Fn(&str) -> Option<usize>) -> Option<PyInt> {
    let (part, start) = part(value, within)?;
    let at = search(part)?;
    Some(number(start + length(&part[..at])))
}

/// The first code point where `needle` occurs within the bounds, or -1.
#[must_use]
pub fn find(value: &str, needle: &str, within: Slice) -> PyInt {
    position(value, within, |part| part.find(needle)).unwrap_or_else(|| PyInt::from(-1))
}

/// The last code point where `needle` occurs within the bounds, or -1.
#[must_use]
pub fn rfind(value: &str, needle: &str, within: Slice) -> PyInt {
    position(value, within, |part| part.rfind(needle)).unwrap_or_else(|| PyInt::from(-1))
}

/// The first code point where `needle` occurs within the bounds.
///
/// # Errors
/// Raises a value error where [`find`] gives -1.
pub fn index_of(value: &str, needle: &str, within: Slice) -> Result<PyInt> {
    position(value, within, |part| part.find(needle)).ok_or(MISSING)
}

/// The last code point where `needle` occurs within the bounds.
///
/// # Errors
/// Raises a value error where [`rfind`] gives -1.
pub fn rindex_of(value: &str, needle: &str, within: Slice) -> Result<PyInt> {
    position(value, within, |part| part.rfind(needle)).ok_or(MISSING)
}

/// Count the occurrences of `needle` within the bounds that do not overlap.
/// An empty needle occurs before each code point and at the end.
#[must_use]
pub fn count(value: &str, needle: &str, within: Slice) -> PyInt {
    let count = part(value, within).map_or(0, |(part, _)| {
        if needle.is_empty() {
            length(part) + 1
        } else {
            part.matches(needle).count()
        }
    });
    number(count)
}

/// Report whether the bounds of `value` start with `prefix`.
#[must_use]
pub fn startswith(value: &str, prefix: &str, within: Slice) -> bool {
    part(value, within).is_some_and(|(part, _)| part.starts_with(prefix))
}

/// Report whether the bounds of `value` end with `suffix`.
#[must_use]
pub fn endswith(value: &str, suffix: &str, within: Slice) -> bool {
    part(value, within).is_some_and(|(part, _)| part.ends_with(suffix))
}

/// Report whether the bounds of `value` start with `prefixes`, a string or a
/// tuple of strings.
///
/// # Errors
/// Raises a type error for a prefix that is neither.
pub fn startswith_any(value: &str, prefixes: &Value, within: Slice) -> Result<bool> {
    affixed(prefixes, |prefix| startswith(value, prefix, within))
}

/// Report whether the bounds of `value` end with `suffixes`, a string or a
/// tuple of strings.
///
/// # Errors
/// Raises a type error for a suffix that is neither.
pub fn endswith_any(value: &str, suffixes: &Value, within: Slice) -> Result<bool> {
    affixed(suffixes, |suffix| endswith(value, suffix, within))
}

fn affixed(affixes: &Value, test: impl Fn(&str) -> bool) -> Result<bool> {
    let affixes = match affixes {
        Value::Tuple(affixes) => affixes.values(),
        affix => slice::from_ref(affix),
    };
    for affix in affixes {
        let Value::Str(affix) = affix else {
            return Err(raise!(
                TypeError,
                "the affix must be str or a tuple of str, not '{}'",
                affix.type_name()
            ));
        };
        if test(affix) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn number(n: usize) -> PyInt {
    BigInt::from(n).into()
}
