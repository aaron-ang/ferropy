//! Operations on Unicode code points.

use std::iter;

use num_bigint::BigInt;
use unicode_general_category::{self, GeneralCategory};

use crate::{
    Exception, ExceptionKind, PyInt, PyList, Result, Slice, Value, format::MEMORY, raise, repeat,
};

mod search;

pub use search::{count, endswith, find, index_of, rfind, rindex_of, startswith};

/// Count code points, including combining marks.
#[must_use]
pub fn length(value: &str) -> PyInt {
    BigInt::from(value.chars().count()).into()
}

/// Look up a code point, counting from the end for negative indices.
///
/// # Errors
/// Raises an index error outside the string.
pub fn index(value: &str, index: &PyInt) -> Result<String> {
    const ERROR: Exception = Exception::new(ExceptionKind::IndexError, "string index out of range");
    let n = index.small().ok_or(ERROR)?;
    let position = usize::try_from(n.unsigned_abs()).map_err(|_| ERROR)?;
    if n < 0 {
        value.chars().rev().nth(position - 1)
    } else {
        value.chars().nth(position)
    }
    .map(|c| c.to_string())
    .ok_or(ERROR)
}

/// The code points a slice selects.
#[must_use]
pub fn slice(value: &str, slice: Slice) -> String {
    let indices = slice.indices(value.chars().count());
    if indices.step == 1 {
        let start = indices.first.unsigned_abs();
        return value.chars().skip(start).take(indices.len).collect();
    }
    let chars = value.chars().collect::<Vec<_>>();
    indices.positions().map(|i| chars[i]).collect()
}

/// Repeat a string `count` times, as `s * n` does.
///
/// # Errors
/// Raises an overflow error for a count outside the index range or a result
/// longer than the index range, and a memory error for a result that does
/// not fit in memory.
pub fn repeat(value: &str, count: &PyInt) -> Result<String> {
    let count = repeat::count(count)?;
    if value.is_empty() || count == 0 {
        return Ok(String::new());
    }
    if value.chars().count() > isize::MAX.unsigned_abs() / count {
        return Err(raise!(OverflowError, "repeated string is too long"));
    }
    let size = value.len().checked_mul(count).ok_or(MEMORY)?;
    let mut out = String::new();
    out.try_reserve_exact(size).map_err(|_| MEMORY)?;
    for _ in 0..count {
        out.push_str(value);
    }
    Ok(out)
}

/// Join the `str` of each value with `separator`, as `print(*values,
/// sep=separator)` writes them.
///
/// # Errors
/// Raises the error that converting a value to `str` raises.
pub fn join_str(values: &[Value], separator: &str) -> Result<String> {
    let texts = values
        .iter()
        .map(Value::to_str)
        .collect::<Result<Vec<_>>>()?;
    Ok(texts.join(separator))
}

/// Iterate over the code points of a string as one-character strings, as
/// `for c in value` does.
pub fn characters(value: String) -> impl Iterator<Item = String> {
    let mut position = 0;
    iter::from_fn(move || {
        let c = value[position..].chars().next()?;
        position += c.len_utf8();
        Some(c.to_string())
    })
}

/// Report whether `needle` occurs in `haystack`, as Python's `in` does.
#[must_use]
pub fn contains(needle: &str, haystack: &str) -> bool {
    haystack.contains(needle)
}

// `str.isspace` adds the ASCII information separators to Rust's White_Space set.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Split a string as `str.split` does, on runs of whitespace or on `separator`.
///
/// # Errors
/// Raises a value error for an empty separator.
pub fn split(value: &str, separator: Option<&str>) -> Result<PyList> {
    let words: Vec<Value> = match separator {
        None => value
            .split(is_space)
            .filter(|word| !word.is_empty())
            .map(|word| Value::Str(word.to_owned()))
            .collect(),
        Some("") => return Err(raise!(ValueError, "empty separator")),
        Some(separator) => value
            .split(separator)
            .map(|word| Value::Str(word.to_owned()))
            .collect(),
    };
    Ok(PyList::new(words))
}

// CPython treats separators and other characters as unprintable, except the ASCII space.
fn is_printable(c: char) -> bool {
    use GeneralCategory::{
        Control, Format, LineSeparator, ParagraphSeparator, PrivateUse, SpaceSeparator, Surrogate,
        Unassigned,
    };
    c == ' '
        || !matches!(
            unicode_general_category::get_general_category(c),
            Control
                | Format
                | Surrogate
                | PrivateUse
                | Unassigned
                | LineSeparator
                | ParagraphSeparator
                | SpaceSeparator
        )
}

/// Quote a string as Python's `repr` does.
///
/// Printability follows the Unicode data of `unicode-general-category` on
/// every release. Each `CPython` release uses its own Unicode version, so it
/// can print a code point differently when the code point's category differs
/// between the two versions.
#[must_use]
pub fn repr(value: &str) -> String {
    let quote = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(value.len() + 2);
    out.push(quote);
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if is_printable(c) => out.push(c),
            c => {
                let code = u32::from(c);
                let escape = match code {
                    0..=0xff => format!("\\x{code:02x}"),
                    0x100..=0xffff => format!("\\u{code:04x}"),
                    _ => format!("\\U{code:08x}"),
                };
                out.push_str(&escape);
            }
        }
    }
    out.push(quote);
    out
}

/// Escape the code points outside ASCII in a `repr`, as Python's `ascii`
/// does.
#[must_use]
pub fn ascii(repr: &str) -> String {
    if repr.is_ascii() {
        return repr.to_owned();
    }
    let mut out = String::with_capacity(repr.len());
    for c in repr.chars() {
        let code = u32::from(c);
        let escape = match code {
            0..=0x7f => {
                out.push(c);
                continue;
            }
            0x80..=0xff => format!("\\x{code:02x}"),
            0x100..=0xffff => format!("\\u{code:04x}"),
            _ => format!("\\U{code:08x}"),
        };
        out.push_str(&escape);
    }
    out
}
