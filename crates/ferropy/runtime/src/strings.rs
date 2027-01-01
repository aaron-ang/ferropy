//! Operations on Unicode code points.

use std::iter;

use icu_properties::{
    CodePointMapData,
    props::{GeneralCategory, GeneralCategoryGroup},
};
use num_bigint::BigInt;

use crate::{
    Exception, ExceptionKind, PyInt, Python, Result, Slice, Value, format::MEMORY, raise, repeat,
};

mod case;
mod classify;
mod pad;
mod search;
mod split;
mod translate;

pub use case::{capitalize, casefold, islower, istitle, isupper, lower, swapcase, title, upper};
pub use classify::{
    isalnum, isalpha, isascii, isdecimal, isdigit, isidentifier, isnumeric, isprintable, isspace,
};
pub use pad::{center, expandtabs, ljust, rjust, zfill};
pub use search::{
    count, endswith, endswith_any, find, index_of, rfind, rindex_of, startswith, startswith_any,
};
pub use split::{
    join, lstrip, partition, removeprefix, removesuffix, replace, rpartition, rsplit, rstrip,
    split, splitlines, strip,
};
pub use translate::{maketrans_dict, maketrans_strings, translate, translate_with};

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
    if value.is_ascii() {
        let bytes = value.as_bytes();
        let indices = slice.indices(bytes.len());
        if indices.step == 1 {
            let start = indices.first.unsigned_abs();
            return value[start..start + indices.len].to_owned();
        }
        let mut out = String::with_capacity(indices.len);
        for i in indices.positions() {
            out.push(char::from(bytes[i]));
        }
        return out;
    }
    let indices = slice.indices(value.chars().count());
    if indices.step == 1 {
        let start = indices.first.unsigned_abs();
        return value.chars().skip(start).take(indices.len).collect();
    }
    if indices.step > 0 {
        let start = indices.first.unsigned_abs();
        let step = indices.step.unsigned_abs();
        return value
            .chars()
            .skip(start)
            .step_by(step)
            .take(indices.len)
            .collect();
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

// CPython treats separators and other characters as unprintable, except the ASCII space.
fn is_printable(c: char) -> bool {
    c == ' '
        || !in_category(
            c,
            GeneralCategoryGroup::Separator.union(GeneralCategoryGroup::Other),
        )
}

pub(crate) fn in_category(c: char, group: GeneralCategoryGroup) -> bool {
    group.contains(CodePointMapData::<GeneralCategory>::new().get(c))
}

/// Quote a string as Python's `repr` does.
///
/// Printability follows the Unicode data of `icu_properties` on every
/// release. Each `CPython` release uses its own Unicode version, so it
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

/// Return the one-character string for Unicode code point `code`, as Python's
/// `chr` does.
///
/// # Errors
/// Raises `ValueError` outside `0..=0x10ffff` or for lone surrogates, and
/// `OverflowError` on Python releases before 3.13 when `code` does not fit a
/// C `long`.
pub fn chr(code: &PyInt, python: Python) -> Result<String> {
    if let Some(n) = code.small()
        && let Ok(n) = u32::try_from(n)
        && n <= 0x10_ffff
    {
        return char::from_u32(n)
            .map(|c| c.to_string())
            .ok_or_else(|| raise!(ValueError, "lone surrogate code points are not supported"));
    }
    if python < Python::V3_13 && code.small().and_then(|n| i32::try_from(n).ok()).is_none() {
        return Err(raise!(
            OverflowError,
            "Python int too large to convert to C int"
        ));
    }
    Err(raise!(ValueError, "chr() arg not in range(0x110000)"))
}

/// Return the Unicode code point of a one-character string, as Python's `ord`
/// does.
///
/// # Errors
/// Raises `TypeError` when `text` does not have length 1.
pub fn ord_str(text: &str) -> Result<PyInt> {
    let mut chars = text.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        Ok(PyInt::from(i64::from(u32::from(ch))))
    } else {
        Err(raise!(
            TypeError,
            "ord() expected a character, but string of length {} found",
            text.chars().count()
        ))
    }
}

/// Return the byte value of a one-byte `bytes` object, as Python's `ord` does.
///
/// # Errors
/// Raises `TypeError` when `bytes` does not have length 1.
pub fn ord_bytes(bytes: &[u8]) -> Result<PyInt> {
    if bytes.len() == 1 {
        Ok(PyInt::from(i64::from(bytes[0])))
    } else {
        Err(raise!(
            TypeError,
            "ord() expected a character, but bytes of length {} found",
            bytes.len()
        ))
    }
}

/// Return the code point or byte value of a one-character `str` or `bytes`, as
/// Python's `ord` does.
///
/// # Errors
/// Raises `TypeError` for any other type or length.
pub fn ord(value: &Value) -> Result<PyInt> {
    match value {
        Value::Str(text) => ord_str(text),
        Value::Bytes(bytes) => ord_bytes(bytes.as_ref()),
        other => Err(raise!(
            TypeError,
            "ord() expected string of length 1, but {} found",
            other.type_name()
        )),
    }
}
