//! Hexadecimal text of `bytes`.

use super::{Buffer, PyBytes, is_space, not_bytes};
use crate::{PyInt, Result, Value, format::MEMORY, raise};

const DIGITS: &[u8; 16] = b"0123456789abcdef";

impl PyBytes {
    /// Write each byte as two digits, with `separator` between groups of
    /// `group` bytes. The groups count from the end, or from the start for a
    /// negative `group`.
    ///
    /// # Errors
    /// Raises a value error for a separator that is not one ASCII character,
    /// an overflow error for a group outside the index range, and a memory
    /// error for a result that does not fit in memory.
    pub fn hex(&self, separator: Option<&Value>, group: &PyInt) -> Result<String> {
        let group = group.index()?;
        let separator = separator.map(ascii).transpose()?;
        let mut out = String::new();
        for (index, &byte) in self.0.iter().enumerate() {
            let position = if group < 0 {
                index
            } else {
                self.0.len() - index
            };
            out.try_reserve(3).map_err(|_| MEMORY)?;
            if let Some(separator) = separator
                && index > 0
                && position.is_multiple_of(group.unsigned_abs())
            {
                out.push(separator);
            }
            for digit in [byte >> 4, byte & 0xf] {
                out.push(char::from(DIGITS[usize::from(digit)]));
            }
        }
        Ok(out)
    }

    /// Read pairs of hexadecimal digits, with whitespace between them.
    ///
    /// # Errors
    /// Raises a value error for any other text.
    pub fn from_hex(text: impl AsRef<[u8]>) -> Result<Self> {
        let text = text.as_ref();
        let mut out = Buffer::default();
        let mut position = 0;
        while let Some(&byte) = text.get(position) {
            if is_space(byte) {
                position += 1;
                continue;
            }
            let mut value = 0;
            for _ in 0..2 {
                let digit = text
                    .get(position)
                    .and_then(|&byte| char::from(byte).to_digit(16))
                    .and_then(|digit| u8::try_from(digit).ok())
                    .ok_or_else(|| {
                        raise!(
                            ValueError,
                            "non-hexadecimal number found in fromhex() arg at position {position}"
                        )
                    })?;
                value = value << 4 | digit;
                position += 1;
            }
            out.push(value)?;
        }
        Ok(out.into())
    }
}

// The one ASCII character of a separator.
fn ascii(separator: &Value) -> Result<char> {
    let (length, first) = match separator {
        Value::Str(text) => (text.chars().count(), text.chars().next()),
        Value::Bytes(bytes) => (bytes.0.len(), bytes.0.first().copied().map(char::from)),
        other => return Err(not_bytes(other)),
    };
    match first {
        Some(first) if length == 1 && first.is_ascii() => Ok(first),
        Some(_) if length == 1 => Err(raise!(ValueError, "sep must be ASCII.")),
        _ => Err(raise!(ValueError, "sep must be length 1.")),
    }
}
