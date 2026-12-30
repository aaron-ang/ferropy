//! Methods that take `str` apart, `join`, which puts parts together, and the
//! methods that strip or replace text.

use super::is_space;
use crate::{PyInt, PyList, PyTuple, Result, Source, Value, raise};

/// Split on `separator`, or on runs of whitespace without one, at most
/// `limit` times unless it is negative.
///
/// # Errors
/// Raises a value error for an empty separator, and an overflow error for a
/// limit outside the index range.
pub fn split(value: &str, separator: Option<&str>, limit: &PyInt) -> Result<PyList> {
    let limit = splits(limit)?;
    let parts = match separator {
        Some(separator) => value
            .splitn(limit.saturating_add(1), nonempty(separator)?)
            .collect(),
        None => split_space(value, limit),
    };
    Ok(list(parts))
}

/// Split as [`split`] does, but from the end, so the parts stay in order.
///
/// # Errors
/// Raises the errors that [`split`] does.
pub fn rsplit(value: &str, separator: Option<&str>, limit: &PyInt) -> Result<PyList> {
    let limit = splits(limit)?;
    let parts = match separator {
        Some(separator) => {
            let mut parts: Vec<&str> = value
                .rsplitn(limit.saturating_add(1), nonempty(separator)?)
                .collect();
            parts.reverse();
            parts
        }
        None => rsplit_space(value, limit),
    };
    Ok(list(parts))
}

// How often a limit lets `split` split.
fn splits(limit: &PyInt) -> Result<usize> {
    Ok(usize::try_from(limit.index()?).unwrap_or(usize::MAX))
}

fn nonempty(separator: &str) -> Result<&str> {
    if separator.is_empty() {
        Err(raise!(ValueError, "empty separator"))
    } else {
        Ok(separator)
    }
}

// Split on runs of whitespace, where the last part keeps the trailing
// whitespace that the limit leaves.
fn split_space(value: &str, limit: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = value.trim_start_matches(is_space);
    for _ in 0..limit {
        if rest.is_empty() {
            break;
        }
        let end = rest.find(is_space).unwrap_or(rest.len());
        parts.push(&rest[..end]);
        rest = rest[end..].trim_start_matches(is_space);
    }
    if !rest.is_empty() {
        parts.push(rest);
    }
    parts
}

// Split from the end on runs of whitespace, where the first part keeps the
// leading whitespace that the limit leaves.
fn rsplit_space(value: &str, limit: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = value.trim_end_matches(is_space);
    for _ in 0..limit {
        if rest.is_empty() {
            break;
        }
        let head = rest.trim_end_matches(|c| !is_space(c));
        parts.push(&rest[head.len()..]);
        rest = head.trim_end_matches(is_space);
    }
    if !rest.is_empty() {
        parts.push(rest);
    }
    parts.reverse();
    parts
}

fn list(parts: Vec<&str>) -> PyList {
    PyList::new(
        parts
            .into_iter()
            .map(|part| Value::Str(part.to_owned()))
            .collect(),
    )
}

// The code points that end a line, which `str.splitlines` splits at.
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Split at line boundaries, which the lines keep if `keep` is set.
#[must_use]
pub fn splitlines(value: &str, keep: bool) -> PyList {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut breaks = value.char_indices().peekable();
    while let Some((at, c)) = breaks.next() {
        if !is_line_break(c) {
            continue;
        }
        let mut end = at + c.len_utf8();
        if c == '\r' && matches!(breaks.peek(), Some((_, '\n'))) {
            breaks.next();
            end += 1;
        }
        lines.push(&value[start..if keep { end } else { at }]);
        start = end;
    }
    if start < value.len() {
        lines.push(&value[start..]);
    }
    list(lines)
}

/// The parts before, at and after the first `separator`.
///
/// # Errors
/// Raises a value error for an empty separator.
pub fn partition(value: &str, separator: &str) -> Result<PyTuple> {
    let separator = nonempty(separator)?;
    Ok(match value.split_once(separator) {
        Some((before, after)) => tuple([before, separator, after]),
        None => tuple([value, "", ""]),
    })
}

/// The parts before, at and after the last `separator`.
///
/// # Errors
/// Raises a value error for an empty separator.
pub fn rpartition(value: &str, separator: &str) -> Result<PyTuple> {
    let separator = nonempty(separator)?;
    Ok(match value.rsplit_once(separator) {
        Some((before, after)) => tuple([before, separator, after]),
        None => tuple(["", "", value]),
    })
}

fn tuple(parts: [&str; 3]) -> PyTuple {
    PyTuple::new(parts.map(|part| Value::Str(part.to_owned())).into())
}

// The code points that `strip` removes: whitespace, or the ones in
// `characters`.
fn strips(characters: Option<&str>) -> impl Fn(char) -> bool + '_ {
    move |c| characters.map_or_else(|| is_space(c), |set| set.contains(c))
}

/// Remove the code points in `characters`, or whitespace without them, from
/// both ends.
#[must_use]
pub fn strip(value: &str, characters: Option<&str>) -> String {
    value.trim_matches(strips(characters)).to_owned()
}

/// Remove the code points that [`strip`] does from the start.
#[must_use]
pub fn lstrip(value: &str, characters: Option<&str>) -> String {
    value.trim_start_matches(strips(characters)).to_owned()
}

/// Remove the code points that [`strip`] does from the end.
#[must_use]
pub fn rstrip(value: &str, characters: Option<&str>) -> String {
    value.trim_end_matches(strips(characters)).to_owned()
}

/// Remove `prefix` from the start, if it is there.
#[must_use]
pub fn removeprefix(value: &str, prefix: &str) -> String {
    value.strip_prefix(prefix).unwrap_or(value).to_owned()
}

/// Remove `suffix` from the end, if it is there.
#[must_use]
pub fn removesuffix(value: &str, suffix: &str) -> String {
    value.strip_suffix(suffix).unwrap_or(value).to_owned()
}

/// Replace the first `count` occurrences of `old` with `new`, or all of them
/// for a negative count. An empty `old` occurs before each code point and at
/// the end.
///
/// # Errors
/// Raises the errors that converting `count` to an integer raises.
pub fn replace(value: &str, old: &str, new: &str, count: &PyInt) -> Result<String> {
    let limit = usize::try_from(count.index()?).unwrap_or(usize::MAX);
    Ok(value.replacen(old, new, limit))
}

/// Join the strings of `source` with `separator` between them.
///
/// # Errors
/// Raises a type error for an item that is not a string, and the errors that
/// iterating `source` raises.
pub fn join(separator: &str, source: Source) -> Result<String> {
    // Like CPython, read every item before checking the first.
    let list = source.into_list()?;
    let mut out = String::new();
    for (index, item) in list.items().iter().enumerate() {
        let Value::Str(text) = item else {
            return Err(raise!(
                TypeError,
                "sequence item {index}: expected str instance, {} found",
                item.type_name()
            ));
        };
        if index > 0 {
            out.push_str(separator);
        }
        out.push_str(text);
    }
    Ok(out)
}
