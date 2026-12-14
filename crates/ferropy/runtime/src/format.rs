//! Python's format specification mini-language, as `format()` and f-strings
//! apply it to `int`, `bool`, `float`, `complex` and `str` values.
//!
//! Each function follows `CPython`'s `Python/formatter_unicode.c`, including
//! the order in which it checks a spec and the messages of the errors it
//! raises. The `n` presentation type formats as Python does in the C locale,
//! which a program uses unless it calls `locale.setlocale`.

use std::{fmt::Write, iter, str};

use unicode_general_category::{self, GeneralCategory};

use crate::{Complex64, PyInt, PyNumber, Python, Result, RuntimeError, float};

/// Format an `int` as `format(value, spec)` does.
///
/// # Errors
/// Raises the `ValueError` Python raises for an invalid spec, and the
/// `OverflowError` for a value that the presentation type cannot hold.
pub fn int(value: &PyInt, spec: &str, python: Python) -> Result<String> {
    if spec.is_empty() {
        return value.to_str();
    }
    integer(value, "int", spec, python)
}

/// Format a `bool` as `format(value, spec)` does: as `str` for an empty
/// spec and as an `int` otherwise.
///
/// # Errors
/// Raises the `ValueError` Python raises for an invalid spec.
pub fn boolean(value: bool, spec: &str, python: Python) -> Result<String> {
    if spec.is_empty() {
        return Ok(if value { "True" } else { "False" }.to_owned());
    }
    integer(&PyInt::from(i64::from(value)), "bool", spec, python)
}

/// Format a `float` as `format(value, spec)` does.
///
/// # Errors
/// Raises the `ValueError` Python raises for an invalid spec.
pub fn float(value: f64, spec: &str, python: Python) -> Result<String> {
    if spec.is_empty() {
        return Ok(float::display(value));
    }
    let spec = Spec::parse(spec, "float", None, '>', python)?;
    match spec.kind {
        None | Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'n' | '%') => {
            real(value, &spec, spec.kind.is_none())
        }
        Some(kind) => Err(unknown(kind, "float")),
    }
}

/// Format a `complex` as `format(value, spec)` does: each part with the
/// rules for a `float`, and the width, fill and alignment applied to the
/// whole result.
///
/// # Errors
/// Raises the `ValueError` Python raises for an invalid spec.
pub fn complex(value: Complex64, spec: &str, python: Python) -> Result<String> {
    if spec.is_empty() {
        return PyNumber::Complex(value).to_str();
    }
    let spec = Spec::parse(spec, "complex", None, '>', python)?;
    if let Some(kind) = spec.kind
        && !matches!(kind, 'e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'n')
    {
        return Err(unknown(kind, "complex"));
    }
    if spec.precision.is_some_and(|p| p > i32::MAX as u64) {
        return Err(value_error("precision too big"));
    }
    if spec.fill == '0' {
        return Err(value_error(
            "Zero padding is not allowed in complex format specifier",
        ));
    }
    if spec.align == '=' {
        return Err(value_error(
            "'=' alignment flag is not allowed in complex format specifier",
        ));
    }
    // Without a type, a positive zero real part is left out, and otherwise
    // the parts are parenthesized, as `str` does.
    let skip_real = spec.kind.is_none() && value.re.to_bits() == 0;
    let parens = spec.kind.is_none() && !skip_real;
    let part = |value, sign| {
        let unpadded = Spec {
            fill: ' ',
            align: '<',
            width: None,
            sign,
            ..spec
        };
        real(value, &unpadded, false)
    };
    let mut text = String::new();
    if parens {
        text.push('(');
    }
    if !skip_real {
        text.push_str(&part(value.re, spec.sign)?);
    }
    // The imaginary part always has a sign unless it stands alone.
    let sign = if skip_real { spec.sign } else { Some('+') };
    text.push_str(&part(value.im, sign)?);
    text.push('j');
    if parens {
        text.push(')');
    }
    pad(&text, text.chars().count(), &spec)
}

/// Format a `str` as `format(value, spec)` does.
///
/// # Errors
/// Raises the `ValueError` Python raises for an invalid spec.
pub fn string(value: &str, spec: &str, python: Python) -> Result<String> {
    if spec.is_empty() {
        return Ok(value.to_owned());
    }
    let spec = Spec::parse(spec, "str", Some('s'), '<', python)?;
    if spec.kind != Some('s') {
        return Err(unknown(spec.kind.unwrap_or('\0'), "str"));
    }
    if let Some(sign) = spec.sign {
        return Err(value_error(if sign == ' ' {
            "Space not allowed in string format specifier"
        } else {
            "Sign not allowed in string format specifier"
        }));
    }
    if spec.no_neg_0 {
        return Err(value_error(
            "Negative zero coercion (z) not allowed in string format specifier",
        ));
    }
    if spec.alternate {
        return Err(value_error(
            "Alternate form (#) not allowed in string format specifier",
        ));
    }
    if spec.align == '=' {
        return Err(value_error(
            "'=' alignment not allowed in string format specifier",
        ));
    }
    let mut len = value.chars().count();
    let precision = spec.precision.and_then(|p| usize::try_from(p).ok());
    let value = match precision {
        Some(precision) if precision < len => {
            len = precision;
            value
                .char_indices()
                .nth(len)
                .map_or(value, |(end, _)| &value[..end])
        }
        _ => value,
    };
    pad(value, len, &spec)
}

// Pad `value`, which has `len` characters, to the spec's width.
fn pad(value: &str, len: usize, spec: &Spec) -> Result<String> {
    let total = spec.width_or(0).max(len);
    let left = match spec.align {
        '>' => total - len,
        '^' => (total - len) / 2,
        _ => 0,
    };
    let mut out = String::new();
    let padding = spec.fill.len_utf8().saturating_mul(total - len);
    out.try_reserve(value.len().saturating_add(padding))
        .map_err(|_| MEMORY)?;
    out.extend(iter::repeat_n(spec.fill, left));
    out.push_str(value);
    out.extend(iter::repeat_n(spec.fill, total - len - left));
    Ok(out)
}

/// Report an object without a format spec of its own: an empty spec
/// formats it as `str`, and any other raises a `TypeError`, as
/// `object.__format__` does.
///
/// # Errors
/// Raises a type error for a nonempty spec.
pub fn object(type_name: &str, spec: &str) -> Result<()> {
    if spec.is_empty() {
        Ok(())
    } else {
        Err(RuntimeError::owned(format!(
            "TypeError: unsupported format string passed to {type_name}.__format__"
        )))
    }
}

const MEMORY: RuntimeError = RuntimeError::new("MemoryError");

// Fail as Python's `MemoryError` does when `size` bytes cannot be
// allocated, before a width or precision asks for them. Rust aborts the
// process on an allocation failure instead.
fn reserve(size: u64) -> Result<()> {
    let size = usize::try_from(size).map_err(|_| MEMORY)?;
    Vec::<u8>::new().try_reserve_exact(size).map_err(|_| MEMORY)
}

fn value_error(message: &str) -> RuntimeError {
    RuntimeError::owned(format!("ValueError: {message}"))
}

// Name a presentation type in a message, escaping the characters that
// `CPython` does not print.
fn code(kind: char) -> String {
    if ('!'..='\x7f').contains(&kind) {
        kind.to_string()
    } else {
        format!("\\x{:x}", u32::from(kind))
    }
}

fn unknown(kind: char, type_name: &str) -> RuntimeError {
    value_error(&format!(
        "Unknown format code '{}' for object of type '{type_name}'",
        code(kind)
    ))
}

// The separators that a spec inserts between groups of digits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grouping {
    None,
    Comma,
    Underscore,
    // Underscores every four digits, for binary, octal and hexadecimal.
    UnderFour,
}

impl Grouping {
    fn separator(self) -> Option<(char, usize)> {
        match self {
            Self::None => None,
            Self::Comma => Some((',', 3)),
            Self::Underscore => Some(('_', 3)),
            Self::UnderFour => Some(('_', 4)),
        }
    }

    fn symbol(self) -> char {
        if self == Self::Comma { ',' } else { '_' }
    }
}

#[derive(Clone, Copy)]
struct Spec {
    fill: char,
    align: char,
    alternate: bool,
    no_neg_0: bool,
    sign: Option<char>,
    width: Option<u64>,
    grouping: Grouping,
    precision: Option<u64>,
    // Python 3.14 groups the digits after the decimal point too.
    fraction: Grouping,
    kind: Option<char>,
}

// The decimal value of a digit, which may be any Unicode decimal digit.
// Unicode encodes each script's digits zero to nine in order, and runs of
// decimal digits hold whole sets of ten.
fn decimal(c: char) -> Option<u64> {
    if let Some(digit) = c.to_digit(10) {
        return Some(u64::from(digit));
    }
    let is_decimal = |c: char| {
        unicode_general_category::get_general_category(c) == GeneralCategory::DecimalNumber
    };
    if c.is_ascii() || !is_decimal(c) {
        return None;
    }
    let mut start = u32::from(c);
    while let Some(previous) = start.checked_sub(1).and_then(char::from_u32)
        && is_decimal(previous)
    {
        start -= 1;
    }
    Some(u64::from((u32::from(c) - start) % 10))
}

// Take the first of `chars` if it is one of `expected`.
fn next(chars: &mut &[char], expected: &[char]) -> Option<char> {
    let (&first, rest) = chars.split_first()?;
    if !expected.contains(&first) {
        return None;
    }
    *chars = rest;
    Some(first)
}

// Read an optional digit group separator from the front of `chars`.
fn read_grouping(chars: &mut &[char]) -> Result<Grouping> {
    let both = || value_error("Cannot specify both ',' and '_'.");
    let mut grouping = Grouping::None;
    if next(chars, &[',']).is_some() {
        grouping = Grouping::Comma;
    }
    if next(chars, &['_']).is_some() {
        if grouping != Grouping::None {
            return Err(both());
        }
        grouping = Grouping::Underscore;
    }
    if chars.first() == Some(&',') && grouping == Grouping::Underscore {
        return Err(both());
    }
    Ok(grouping)
}

// Read decimal digits from the front of `chars`, returning the value and
// how many digits there were. Values must fit Python's `Py_ssize_t`.
fn read_integer(chars: &mut &[char]) -> Result<(u64, usize)> {
    let mut value: u64 = 0;
    let mut count = 0;
    while let Some(digit) = chars.first().copied().and_then(decimal) {
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(digit))
            .filter(|&v| i64::try_from(v).is_ok())
            .ok_or_else(|| value_error("Too many decimal digits in format string"))?;
        count += 1;
        *chars = &chars[1..];
    }
    Ok((value, count))
}

impl Spec {
    fn parse(
        text: &str,
        type_name: &str,
        default_kind: Option<char>,
        default_align: char,
        python: Python,
    ) -> Result<Self> {
        let all: Vec<char> = text.chars().collect();
        let mut chars = all.as_slice();
        let is_align = |c: char| matches!(c, '<' | '>' | '=' | '^');
        let mut spec = Self {
            fill: ' ',
            align: default_align,
            alternate: false,
            no_neg_0: false,
            sign: None,
            width: None,
            grouping: Grouping::None,
            precision: None,
            fraction: Grouping::None,
            kind: default_kind,
        };
        let mut fill_specified = false;
        let mut align_specified = false;
        if let [fill, align, ..] = *chars
            && is_align(align)
        {
            (spec.fill, spec.align) = (fill, align);
            (fill_specified, align_specified) = (true, true);
            chars = &chars[2..];
        } else if let [align, ..] = *chars
            && is_align(align)
        {
            spec.align = align;
            align_specified = true;
            chars = &chars[1..];
        }
        spec.sign = next(&mut chars, &['+', '-', ' ']);
        spec.no_neg_0 = next(&mut chars, &['z']).is_some();
        spec.alternate = next(&mut chars, &['#']).is_some();
        if !fill_specified && next(&mut chars, &['0']).is_some() {
            spec.fill = '0';
            if !align_specified && default_align == '>' {
                spec.align = '=';
            }
        }
        let (width, digits) = read_integer(&mut chars)?;
        spec.width = (digits > 0).then_some(width);
        spec.grouping = read_grouping(&mut chars)?;
        if next(&mut chars, &['.']).is_some() {
            let (precision, digits) = read_integer(&mut chars)?;
            spec.precision = Some(precision);
            if python >= Python::V3_14 {
                spec.fraction = read_grouping(&mut chars)?;
                // A separator alone gives no precision.
                if spec.fraction != Grouping::None && digits == 0 {
                    spec.precision = None;
                }
            }
            if digits == 0 && spec.fraction == Grouping::None {
                return Err(value_error("Format specifier missing precision"));
            }
        }
        match *chars {
            [] => {}
            [kind] => spec.kind = Some(kind),
            _ => {
                return Err(value_error(&format!(
                    "Invalid format specifier '{text}' for object of type '{type_name}'"
                )));
            }
        }
        if spec.grouping != Grouping::None {
            match spec.kind {
                None | Some('d' | 'e' | 'f' | 'g' | 'E' | 'G' | '%' | 'F') => {}
                Some('b' | 'o' | 'x' | 'X') if spec.grouping == Grouping::Underscore => {
                    spec.grouping = Grouping::UnderFour;
                }
                Some(kind) => return Err(separator_error(spec.grouping, kind)),
            }
        }
        if spec.kind == Some('n') && spec.fraction != Grouping::None {
            return Err(separator_error(spec.fraction, 'n'));
        }
        Ok(spec)
    }

    // The bytes that the width's padding can take.
    fn width_bytes(&self) -> u64 {
        let fill = u64::try_from(self.fill.len_utf8()).expect("a char is short");
        self.width.unwrap_or(0).saturating_mul(fill)
    }

    // The width, or `default` when the spec gives none.
    fn width_or(&self, default: usize) -> usize {
        self.width.map_or(default, |width| {
            usize::try_from(width).unwrap_or(usize::MAX)
        })
    }
}

fn separator_error(grouping: Grouping, kind: char) -> RuntimeError {
    value_error(&format!(
        "Cannot specify '{}' with '{}'.",
        grouping.symbol(),
        code(kind)
    ))
}

fn integer(value: &PyInt, type_name: &str, spec: &str, python: Python) -> Result<String> {
    let spec = Spec::parse(spec, type_name, Some('d'), '>', python)?;
    match spec.kind {
        Some('b' | 'c' | 'd' | 'o' | 'x' | 'X' | 'n') => long(value, &spec),
        Some('e' | 'E' | 'f' | 'F' | 'g' | 'G' | '%') => {
            let value = value.float().map_err(|_| {
                RuntimeError::new("OverflowError: int too large to convert to float")
            })?;
            real(value, &spec, false)
        }
        kind => Err(unknown(kind.unwrap_or('\0'), type_name)),
    }
}

fn long(value: &PyInt, spec: &Spec) -> Result<String> {
    if spec.precision.is_some() {
        return Err(value_error(
            "Precision not allowed in integer format specifier",
        ));
    }
    if spec.no_neg_0 {
        return Err(value_error(
            "Negative zero coercion (z) not allowed in integer format specifier",
        ));
    }
    let kind = spec.kind.unwrap_or('d');
    if kind == 'c' {
        if spec.sign.is_some() {
            return Err(value_error(
                "Sign not allowed with integer format specifier 'c'",
            ));
        }
        if spec.alternate {
            return Err(value_error(
                "Alternate form (#) not allowed with integer format specifier 'c'",
            ));
        }
        // Python reads the value as a C `long`, which is 32 bits on Windows.
        let long = value
            .small()
            .filter(|&n| cfg!(not(windows)) || i32::try_from(n).is_ok())
            .ok_or(RuntimeError::new(
                "OverflowError: Python int too large to convert to C long",
            ))?;
        let c = u32::try_from(long)
            .ok()
            .filter(|&n| n <= 0x10_ffff)
            .ok_or(RuntimeError::new(
                "OverflowError: %c arg not in range(0x110000)",
            ))?;
        // Rust strings cannot hold the lone surrogates that Python can.
        let c = char::from_u32(c).ok_or(RuntimeError::new(
            "ValueError: lone surrogate code points are not supported",
        ))?;
        let number = Number {
            negative: false,
            prefix: "",
            digits: "",
            fraction: None,
            remainder: &c.to_string(),
        };
        return layout(spec, &number, Grouping::None);
    }
    let (radix, prefix) = match kind {
        'b' => (2, "0b"),
        'o' => (8, "0o"),
        'x' => (16, "0x"),
        'X' => (16, "0X"),
        _ => (10, ""),
    };
    let negative = *value < PyInt::from(0);
    let mut digits = if radix == 10 {
        let mut text = value.to_str()?;
        if negative {
            text.remove(0);
        }
        text
    } else {
        value.magnitude_radix(radix)
    };
    if kind == 'X' {
        digits.make_ascii_uppercase();
    }
    let number = Number {
        negative,
        prefix: if spec.alternate { prefix } else { "" },
        digits: &digits,
        fraction: None,
        remainder: "",
    };
    // The C locale groups no digits.
    let grouping = if kind == 'n' {
        Grouping::None
    } else {
        spec.grouping
    };
    layout(spec, &number, grouping)
}

// Format a float. `add_dot_0` keeps a `.0` on integral values without an
// exponent, as a `float` without a presentation type does.
fn real(value: f64, spec: &Spec, add_dot_0: bool) -> Result<String> {
    let precision = match spec.precision {
        Some(precision) if precision > i32::MAX as u64 => {
            return Err(value_error("precision too big"));
        }
        precision => precision,
    };
    let mut kind = spec.kind.unwrap_or('r');
    let mut value = value;
    let default_precision = if spec.kind.is_none() { 0 } else { 6 };
    let percent = kind == '%';
    if kind == 'n' {
        kind = 'g';
    }
    if percent {
        kind = 'f';
        value *= 100.0;
    }
    if precision.is_some() && kind == 'r' {
        kind = 'g';
    }
    let flags = Flags {
        alternate: spec.alternate,
        add_dot_0,
        no_neg_0: spec.no_neg_0,
    };
    let precision = precision.unwrap_or(default_precision);
    reserve(precision)?;
    let mut text = to_string(value, kind, precision, flags);
    if percent {
        text.push('%');
    }
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.as_str()),
    };
    let split = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(split);
    let (fraction, remainder) = match rest.strip_prefix('.') {
        Some(rest) => {
            let split = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            let (fraction, remainder) = rest.split_at(split);
            (Some(fraction), remainder)
        }
        None => (None, rest),
    };
    let number = Number {
        negative,
        prefix: "",
        digits,
        fraction: fraction.map(|digits| (digits, spec.fraction)),
        remainder,
    };
    let grouping = if spec.kind == Some('n') {
        Grouping::None
    } else {
        spec.grouping
    };
    layout(spec, &number, grouping)
}

// The parts of a formatted number, as `CPython` lays them out:
// `[sign][prefix][digits][.fraction][remainder]`, where the remainder is an
// exponent, a percent sign, `inf` or `nan`, or the character of `c`.
struct Number<'a> {
    negative: bool,
    prefix: &'a str,
    digits: &'a str,
    // The digits after a decimal point and their grouping, if there is a
    // point.
    fraction: Option<(&'a str, Grouping)>,
    remainder: &'a str,
}

// Pad and group a number to the spec's width, as `calc_number_widths` and
// `fill_number` do.
fn layout(spec: &Spec, number: &Number, grouping: Grouping) -> Result<String> {
    reserve(spec.width_bytes())?;
    let sign = match (spec.sign, number.negative) {
        (_, true) => Some('-'),
        (Some('+'), false) => Some('+'),
        (Some(' '), false) => Some(' '),
        _ => None,
    };
    let (fraction, decimal) = match number.fraction {
        Some((digits, grouping)) => (forward(digits, grouping), 1),
        None => (String::new(), 0),
    };
    let width = spec
        .width
        .map_or(-1, |width| i64::try_from(width).unwrap_or(i64::MAX));
    let fixed = i64::from(sign.is_some())
        + len(number.prefix)
        + decimal
        + len(&fraction)
        + len(number.remainder);
    let min_width = if spec.fill == '0' && spec.align == '=' {
        width - fixed
    } else {
        0
    };
    let digits = if number.digits.is_empty() {
        String::new()
    } else {
        backward(number.digits, min_width, grouping)
    };
    let padding = usize::try_from(width - fixed - len(&digits)).unwrap_or(0);
    let (left, inner, right) = match spec.align {
        '<' => (0, 0, padding),
        '^' => (padding / 2, 0, padding - padding / 2),
        '=' => (0, padding, 0),
        _ => (padding, 0, 0),
    };
    let fill = |n| iter::repeat_n(spec.fill, n);
    let mut out = String::new();
    out.extend(fill(left));
    out.extend(sign);
    out.push_str(number.prefix);
    out.extend(fill(inner));
    out.push_str(&digits);
    if decimal == 1 {
        out.push('.');
    }
    out.push_str(&fraction);
    out.push_str(number.remainder);
    out.extend(fill(right));
    Ok(out)
}

// The number of characters in `text`, as Python's width counts them.
fn len(text: &str) -> i64 {
    i64::try_from(text.chars().count()).unwrap_or(i64::MAX)
}

// Group integer digits from the right, padding them with zeros to
// `min_width`, as `_PyUnicode_InsertThousandsGrouping` does.
fn backward(digits: &str, min_width: i64, grouping: Grouping) -> String {
    let mut min_width = min_width.max(0);
    let mut remaining = len(digits);
    let Some((separator, size)) = grouping.separator() else {
        let zeros = usize::try_from(min_width - remaining).unwrap_or(0);
        return "0".repeat(zeros) + digits;
    };
    let size = i64::try_from(size).expect("groups are small");
    let mut groups = Vec::new();
    loop {
        let len = size.min(remaining.max(min_width).max(1));
        let chars = remaining.min(len);
        let zeros = usize::try_from(len - chars).expect("a group holds its digits");
        let end = usize::try_from(remaining).expect("digits remain");
        let start = usize::try_from(remaining - chars).expect("digits remain");
        groups.push("0".repeat(zeros) + &digits[start..end]);
        remaining -= chars;
        min_width -= len;
        if remaining <= 0 && min_width <= 0 {
            break;
        }
        min_width -= 1;
    }
    groups.reverse();
    groups.join(&separator.to_string())
}

// Group fraction digits from the left, as Python 3.14 does.
fn forward(digits: &str, grouping: Grouping) -> String {
    let Some((separator, size)) = grouping.separator() else {
        return digits.to_owned();
    };
    let groups: Vec<&str> = digits
        .as_bytes()
        .chunks(size)
        .map(|chunk| str::from_utf8(chunk).expect("digits are ASCII"))
        .collect();
    groups.join(&separator.to_string())
}

#[derive(Clone, Copy)]
struct Flags {
    alternate: bool,
    add_dot_0: bool,
    no_neg_0: bool,
}

// How `_Py_dg_dtoa` chooses the digits of a float.
#[derive(Clone, Copy)]
enum Mode {
    // The fewest digits that read back as the same float.
    Shortest,
    // This many significant digits.
    Significant(usize),
    // This many digits after the decimal point.
    Fixed(usize),
}

// The correctly rounded decimal digits of a positive finite float, without
// leading or trailing zeros, and the position of the decimal point relative
// to the first digit, as `_Py_dg_dtoa` returns them. Ties round to even.
fn digits(value: f64, mode: Mode) -> (String, i64) {
    if value == 0.0 {
        return ("0".to_owned(), 1);
    }
    // Rust's shortest form rounds ties away from zero, but Ryu's rounds them
    // to even, as Python does. Its fixed and scientific forms round exactly.
    // A float's exact decimal expansion has at most 1074 digits after the
    // point and 767 significant digits, so more precision only adds zeros,
    // which are trimmed below. Clamping also keeps the precision within
    // what Rust's formatter accepts.
    let mut buffer = ryu::Buffer::new();
    let text = match mode {
        Mode::Shortest => buffer.format_finite(value).to_owned(),
        Mode::Significant(n) => format!("{value:.*e}", n.min(767) - 1),
        Mode::Fixed(n) => format!("{value:.*}", n.min(1074)),
    };
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i64 = exponent.parse().expect("an integer exponent");
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{whole}{fraction}");
    let significant = all.trim_start_matches('0');
    let leading = all.len() - significant.len();
    let significant = significant.trim_end_matches('0');
    if significant.is_empty() {
        // Only a fixed precision rounds a nonzero value to no digits.
        let places = if let Mode::Fixed(n) = mode { n } else { 0 };
        return (
            String::new(),
            -i64::try_from(places).expect("precision fits"),
        );
    }
    let point = i64::try_from(whole.len()).expect("short") + exponent
        - i64::try_from(leading).expect("short");
    (significant.to_owned(), point)
}

// Convert a float to text as `PyOS_double_to_string` does for the format
// codes `e`, `f`, `g` and `r`, and their uppercase forms.
fn to_string(value: f64, kind: char, precision: u64, flags: Flags) -> String {
    let precision = usize::try_from(precision).expect("precision fits in an int");
    let upper = kind.is_ascii_uppercase();
    let kind = kind.to_ascii_lowercase();
    let (mode, precision) = match kind {
        'e' => (Mode::Significant(precision + 1), precision + 1),
        'f' => (Mode::Fixed(precision), precision),
        'g' => (Mode::Significant(precision.max(1)), precision.max(1)),
        _ => (Mode::Shortest, 0),
    };
    let mut out = String::new();
    if value.is_nan() {
        out.push_str(if upper { "NAN" } else { "nan" });
        return out;
    }
    if value.is_sign_negative() {
        out.push('-');
    }
    if value.is_infinite() {
        out.push_str(if upper { "INF" } else { "inf" });
        return out;
    }
    let (digits, mut point) = digits(value.abs(), mode);
    if flags.no_neg_0 && (digits.is_empty() || digits == "0") && out == "-" {
        out.clear();
    }
    let count = i64::try_from(digits.len()).expect("digits fit");
    let precision = i64::try_from(precision).expect("precision fits");
    let mut end = count;
    let mut exponential = false;
    match kind {
        'e' => {
            exponential = true;
            end = precision;
        }
        'f' => end = point + precision,
        'g' => {
            let limit = if flags.add_dot_0 {
                precision - 1
            } else {
                precision
            };
            exponential = point <= -4 || point > limit;
            if flags.alternate {
                end = precision;
            }
        }
        _ => exponential = point <= -4 || point > 16,
    }
    let mut exponent = 0;
    if exponential {
        exponent = point - 1;
        point = 1;
    }
    let start = if point <= 0 { point - 1 } else { 0 };
    end = if !exponential && flags.add_dot_0 {
        end.max(point + 1)
    } else {
        end.max(point)
    };
    let zeros = |out: &mut String, n: i64| {
        out.extend(iter::repeat_n('0', usize::try_from(n).unwrap_or(0)));
    };
    if point <= 0 {
        zeros(&mut out, point - start);
        out.push('.');
        zeros(&mut out, -point);
    } else {
        zeros(&mut out, -start);
    }
    if 0 < point && point <= count {
        let split = usize::try_from(point).expect("point is positive");
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    } else {
        out.push_str(&digits);
    }
    if count < point {
        zeros(&mut out, point - count);
        out.push('.');
        zeros(&mut out, end - point);
    } else {
        zeros(&mut out, end - count);
    }
    if out.ends_with('.') && !flags.alternate {
        out.pop();
    }
    if exponential {
        out.push(if upper { 'E' } else { 'e' });
        write!(out, "{exponent:+03}").expect("writing to a String succeeds");
    }
    out
}
