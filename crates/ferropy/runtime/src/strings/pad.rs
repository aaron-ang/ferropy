//! Methods that pad `str` to a width, and expand its tabs.

use std::iter;

use crate::{PyInt, Result, format::MEMORY, layout, raise};

// How many code points a value lacks to be `width` long.
fn missing(value: &str, width: &PyInt) -> Result<usize> {
    let width = usize::try_from(width.index()?).unwrap_or(0);
    Ok(width.saturating_sub(value.chars().count()))
}

// The character that a fill argument holds.
fn fill(fill: &str) -> Result<char> {
    let mut chars = fill.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(c),
        _ => Err(raise!(
            TypeError,
            "The fill character must be exactly one character long"
        )),
    }
}

// Add `left` characters before `value` and `right` after it.
fn pad(value: &str, left: usize, right: usize, fill: char) -> Result<String> {
    let mut out = String::new();
    let fills = left + right;
    let size = fills
        .checked_mul(fill.len_utf8())
        .and_then(|size| size.checked_add(value.len()))
        .filter(|&size| isize::try_from(size).is_ok())
        .ok_or(MEMORY)?;
    out.try_reserve_exact(size).map_err(|_| MEMORY)?;
    out.extend(iter::repeat_n(fill, left));
    out.push_str(value);
    out.extend(iter::repeat_n(fill, right));
    Ok(out)
}

/// Pad both sides with `fill`, which puts the odd character on the left where
/// the width is odd.
///
/// # Errors
/// Raises an overflow error for a width outside the index range, a type
/// error for a fill that is not one character, and a memory error for a
/// result that does not fit in memory.
pub fn center(value: &str, width: &PyInt, fill_text: &str) -> Result<String> {
    let lacks = missing(value, width)?;
    let fill = fill(fill_text)?;
    let left = layout::centered(lacks, value.chars().count() + lacks);
    pad(value, left, lacks - left, fill)
}

/// Pad the end with `fill`.
///
/// # Errors
/// Raises the errors that [`center`] does.
pub fn ljust(value: &str, width: &PyInt, fill_text: &str) -> Result<String> {
    let lacks = missing(value, width)?;
    pad(value, 0, lacks, fill(fill_text)?)
}

/// Pad the start with `fill`.
///
/// # Errors
/// Raises the errors that [`center`] does.
pub fn rjust(value: &str, width: &PyInt, fill_text: &str) -> Result<String> {
    let lacks = missing(value, width)?;
    pad(value, lacks, 0, fill(fill_text)?)
}

/// Pad the start with zeros, after a sign.
///
/// # Errors
/// Raises an overflow error for a width outside the index range, and a
/// memory error for a result that does not fit in memory.
pub fn zfill(value: &str, width: &PyInt) -> Result<String> {
    let lacks = missing(value, width)?;
    let sign = usize::from(value.starts_with(['+', '-']));
    let (sign, digits) = value.split_at(sign);
    let size = value
        .len()
        .checked_add(lacks)
        .filter(|&size| isize::try_from(size).is_ok())
        .ok_or(MEMORY)?;
    let mut out = String::new();
    out.try_reserve_exact(size).map_err(|_| MEMORY)?;
    out.push_str(sign);
    out.extend(iter::repeat_n('0', lacks));
    out.push_str(digits);
    Ok(out)
}

/// Replace each tab with spaces up to the next multiple of `size` in its
/// line, or remove it where the size is not positive.
///
/// # Errors
/// Raises an overflow error for a size outside the range of a C `int`, and a
/// memory error for a result that does not fit in memory.
pub fn expandtabs(value: &str, size: &PyInt) -> Result<String> {
    let size = usize::try_from(size.c_int()?).unwrap_or(0);
    let mut out = String::new();
    for c in layout::expand_tabs(value.chars(), size, ['\t', ' '], ['\n', '\r']) {
        out.try_reserve(c.len_utf8()).map_err(|_| MEMORY)?;
        out.push(c);
    }
    Ok(out)
}
