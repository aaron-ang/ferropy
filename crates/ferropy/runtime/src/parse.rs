//! Parse the text that `int`, `float` and `complex` accept, as `CPython` does.

use std::str;

use num_bigint::BigInt;

use crate::{
    Complex64, Exception, PyBytes, PyInt, Result, format, identity, int::MAX_STR_DIGITS, raise,
};

/// Parse `text` as `int(text, base)` does. A base of 0 reads a prefix.
///
/// # Errors
/// Raises `ValueError` for text that is not an integer, a base outside 0 and
/// 2 to 36, or more digits than Python allows in a base that is not a power of two.
pub fn int(text: &str, base: &PyInt) -> Result<PyInt> {
    let base = base
        .small()
        .and_then(|base| u32::try_from(base).ok())
        .filter(|&base| base == 0 || (2..=36).contains(&base))
        .ok_or_else(|| raise!(ValueError, "int() base must be >= 2 and <= 36, or 0"))?;
    let invalid = || raise!(ValueError, "invalid literal for int() with base {base}");
    let text = canonical(text);
    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(&text)),
    };
    let (radix, prefixed) = match (base, unsigned.as_bytes()) {
        (0 | 16, [b'0', b'x' | b'X', ..]) => (16, true),
        (0 | 8, [b'0', b'o' | b'O', ..]) => (8, true),
        (0 | 2, [b'0', b'b' | b'B', ..]) => (2, true),
        (0, _) => (10, false),
        (base, _) => (base, false),
    };
    let digits = if prefixed {
        let digits = &unsigned[2..];
        digits.strip_prefix('_').unwrap_or(digits)
    } else {
        unsigned
    };
    // `parse_bytes` accepts a sign, which cannot follow the first one.
    let digits = without_underscores(digits, radix)
        .filter(|digits| digits.starts_with(|c: char| c.is_digit(radix)))
        .ok_or_else(invalid)?;
    // CPython limits only the bases that are not powers of two.
    if !radix.is_power_of_two() && digits.len() > MAX_STR_DIGITS {
        return Err(Exception::STR_DIGITS);
    }
    let magnitude = BigInt::parse_bytes(digits.as_bytes(), radix).ok_or_else(invalid)?;
    // Base 0 takes no leading zero before a nonzero digit, as in a literal.
    if base == 0 && !prefixed && digits.starts_with('0') && magnitude != BigInt::ZERO {
        return Err(invalid());
    }
    Ok(PyInt::from(if negative { -magnitude } else { magnitude }))
}

/// Parse `bytes` as `int(bytes, base)` does.
///
/// # Errors
/// Raises the errors of [`int`].
pub fn int_bytes(bytes: &PyBytes, base: &PyInt) -> Result<PyInt> {
    int(ascii(bytes), base)
}

/// Parse `text` as `float(text)` does, so that `1e400` is infinite.
///
/// # Errors
/// Raises `ValueError` for text that is not a number.
pub fn float(text: &str) -> Result<f64> {
    decimal(&canonical(text))
        .map(identity::fresh)
        .ok_or_else(|| raise!(ValueError, "could not convert string to float"))
}

/// Parse `bytes` as `float(bytes)` does.
///
/// # Errors
/// Raises `ValueError` for bytes that are not a number.
pub fn float_bytes(bytes: &PyBytes) -> Result<f64> {
    float(ascii(bytes))
}

/// Parse `text` as `complex(text)` does. The number is a new object.
///
/// # Errors
/// Raises `ValueError` for text that is not a number, such as one with spaces
/// around its inner sign.
pub fn complex(text: &str) -> Result<Complex64> {
    let text = canonical(text);
    let inner = text
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'))
        .map_or(text.as_str(), str::trim);
    components(inner)
        .map(identity::fresh)
        .ok_or_else(|| raise!(ValueError, "complex() arg is a malformed string"))
}

// Read `real`, `imaginary j` or both. `num-complex` also takes `i`, inner
// spaces and the imaginary part first, which Python rejects.
fn components(text: &str) -> Option<Complex64> {
    let Some(parts) = text.strip_suffix(['j', 'J']) else {
        return Some(Complex64::new(decimal(text)?, 0.0));
    };
    // The imaginary part starts at the last sign that is not an exponent's.
    let start = parts
        .rfind(['+', '-'])
        .filter(|&sign| !parts[..sign].ends_with(['e', 'E']))
        .or_else(|| {
            let mantissa = parts.rfind(['e', 'E'])?;
            parts[..mantissa].rfind(['+', '-'])
        })
        .unwrap_or(0);
    let (real, imaginary) = parts.split_at(start);
    let real = if real.is_empty() { 0.0 } else { decimal(real)? };
    let imaginary = match imaginary {
        "" | "+" => 1.0,
        "-" => -1.0,
        digits => decimal(digits)?,
    };
    Some(Complex64::new(real, imaginary))
}

// The number that `text` writes in ASCII digits, if it is one. Rust reads
// `inf`, `infinity` and `nan` in any case, with a sign, and it rounds a decimal
// to the nearest binary64 as Python does.
fn decimal(text: &str) -> Option<f64> {
    without_underscores(text, 10)?.parse().ok()
}

// The text of `bytes`, or an empty one, which is no number either, if a byte
// is not ASCII.
fn ascii(bytes: &PyBytes) -> &str {
    let bytes: &[u8] = bytes.as_ref();
    str::from_utf8(bytes)
        .ok()
        .filter(|text| text.is_ascii())
        .unwrap_or_default()
}

// `text` without the whitespace around it, and with every decimal digit of
// Unicode as an ASCII one.
fn canonical(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| {
            format::decimal(c)
                .and_then(|digit| u8::try_from(digit).ok())
                .map_or(c, |digit| char::from(b'0' + digit))
        })
        .collect()
}

// `text` without its underscores, or `None` if one of them does not stand
// between two digits.
fn without_underscores(text: &str, radix: u32) -> Option<String> {
    let digit = |c: char| c.is_digit(radix);
    let parts = text.split('_').collect::<Vec<_>>();
    parts
        .windows(2)
        .all(|pair| pair[0].ends_with(digit) && pair[1].starts_with(digit))
        .then(|| parts.concat())
}

#[cfg(test)]
mod tests;
