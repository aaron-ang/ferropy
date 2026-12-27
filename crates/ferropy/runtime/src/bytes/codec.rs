//! Conversions between `str` and `bytes`.

use std::{fmt::Write, slice, str};

use super::PyBytes;
use crate::{Exception, Result, raise};

/// A text encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// `utf-8`.
    Utf8,
    /// `ascii`.
    Ascii,
    /// `latin-1`.
    Latin1,
}

/// What to do with text or bytes that an encoding cannot represent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Errors {
    /// Raise a Unicode error.
    Strict,
    /// Leave them out.
    Ignore,
    /// Put a replacement character in their place.
    Replace,
    /// Put an escape sequence in their place.
    BackslashReplace,
    /// Put an XML character reference in their place, when encoding.
    XmlCharRefReplace,
}

impl Encoding {
    fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Ascii => "ascii",
            Self::Latin1 => "latin-1",
        }
    }
}

fn escaped(c: char) -> String {
    let code = u32::from(c);
    match code {
        0..=0xff => format!("\\x{code:02x}"),
        0x100..=0xffff => format!("\\u{code:04x}"),
        _ => format!("\\U{code:08x}"),
    }
}

// The error for `count` characters from `c`, at `start`.
fn unencodable(encoding: Encoding, limit: u32, c: char, start: usize, count: usize) -> Exception {
    let name = encoding.name();
    if count == 1 {
        let c = escaped(c);
        return raise!(
            UnicodeEncodeError,
            "'{name}' codec can't encode character '{c}' in position {start}: ordinal not in range({limit})"
        );
    }
    raise!(
        UnicodeEncodeError,
        "'{name}' codec can't encode characters in position {start}-{}: ordinal not in range({limit})",
        start + count - 1
    )
}

impl PyBytes {
    /// Encode `text`, as `str.encode` does.
    ///
    /// # Errors
    /// Raises a Unicode encode error for a character that `encoding` lacks,
    /// where `errors` is strict.
    pub fn encode(text: &str, encoding: Encoding, errors: Errors) -> Result<Self> {
        let limit = match encoding {
            Encoding::Utf8 => return Ok(Self::new(text.as_bytes())),
            Encoding::Ascii => 0x80,
            Encoding::Latin1 => 0x100,
        };
        let mut out = Vec::with_capacity(text.len());
        let mut escape = String::new();
        for (index, c) in text.chars().enumerate() {
            let code = u32::from(c);
            if let Some(byte) = u8::try_from(code).ok().filter(|_| code < limit) {
                out.push(byte);
                continue;
            }
            escape.clear();
            match errors {
                Errors::Strict => {
                    let count = text
                        .chars()
                        .skip(index)
                        .take_while(|&c| u32::from(c) >= limit)
                        .count();
                    return Err(unencodable(encoding, limit, c, index, count));
                }
                Errors::Ignore => {}
                Errors::Replace => escape.push('?'),
                Errors::BackslashReplace => escape.push_str(&escaped(c)),
                Errors::XmlCharRefReplace => {
                    write!(escape, "&#{code};").expect("writing to a String succeeds");
                }
            }
            out.extend_from_slice(escape.as_bytes());
        }
        Ok(Self(out.into()))
    }

    /// Decode the bytes, as `bytes.decode` does.
    ///
    /// # Errors
    /// Raises a Unicode decode error for bytes that are not valid in
    /// `encoding`, where `errors` is strict, and a type error for them where
    /// `errors` only applies to encoding.
    pub fn decode(&self, encoding: Encoding, errors: Errors) -> Result<String> {
        match encoding {
            Encoding::Latin1 => Ok(self.0.iter().copied().map(char::from).collect()),
            Encoding::Utf8 => {
                let mut out = String::with_capacity(self.0.len());
                let mut position = 0;
                for chunk in self.0.utf8_chunks() {
                    out.push_str(chunk.valid());
                    position += chunk.valid().len();
                    let invalid = chunk.invalid();
                    if !invalid.is_empty() {
                        let reason = || self.malformed(position, invalid.len());
                        recover(&mut out, invalid, (encoding, errors), position, reason)?;
                        position += invalid.len();
                    }
                }
                Ok(out)
            }
            Encoding::Ascii => {
                let mut out = String::with_capacity(self.0.len());
                for (position, byte) in self.0.iter().enumerate() {
                    if byte.is_ascii() {
                        out.push(char::from(*byte));
                    } else {
                        let reason = || "ordinal not in range(128)";
                        let invalid = slice::from_ref(byte);
                        recover(&mut out, invalid, (encoding, errors), position, reason)?;
                    }
                }
                Ok(out)
            }
        }
    }

    // Why the `length` bytes at `position` are not UTF-8.
    fn malformed(&self, position: usize, length: usize) -> &'static str {
        let first = self.0[position];
        let truncated = str::from_utf8(&self.0[position..])
            .is_err_and(|error| error.valid_up_to() == 0 && error.error_len().is_none());
        if truncated {
            "unexpected end of data"
        } else if length == 1 && !(0xc2..=0xf4).contains(&first) {
            "invalid start byte"
        } else {
            "invalid continuation byte"
        }
    }
}

// Decode bytes at `position` that are not valid.
fn recover(
    out: &mut String,
    invalid: &[u8],
    (encoding, errors): (Encoding, Errors),
    position: usize,
    reason: impl Fn() -> &'static str,
) -> Result<()> {
    match errors {
        Errors::Strict => {
            let (name, reason) = (encoding.name(), reason());
            return Err(if let [byte] = invalid {
                raise!(
                    UnicodeDecodeError,
                    "'{name}' codec can't decode byte 0x{byte:02x} in position {position}: {reason}"
                )
            } else {
                raise!(
                    UnicodeDecodeError,
                    "'{name}' codec can't decode bytes in position {position}-{}: {reason}",
                    position + invalid.len() - 1
                )
            });
        }
        Errors::Ignore => {}
        Errors::Replace => out.push(char::REPLACEMENT_CHARACTER),
        Errors::BackslashReplace => {
            for byte in invalid {
                write!(out, "\\x{byte:02x}").expect("writing to a String succeeds");
            }
        }
        Errors::XmlCharRefReplace => {
            return Err(raise!(
                TypeError,
                "don't know how to handle UnicodeDecodeError in error callback"
            ));
        }
    }
    Ok(())
}
