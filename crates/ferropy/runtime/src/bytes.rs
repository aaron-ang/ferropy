//! Python bytes as immutable shared buffers.

use std::{fmt::Write, rc::Rc};

use num_bigint::BigInt;

use crate::{
    Exception, ExceptionKind, PyInt, Result, Slice, Value, compare::Order, format::MEMORY, raise,
    repeat, value::position,
};

/// A Python `bytes`. Its contents never change, so cloning it is not
/// observable.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PyBytes(Rc<[u8]>);

impl PyBytes {
    /// Copy a literal's contents.
    #[must_use]
    pub fn new(contents: &[u8]) -> Self {
        Self(contents.into())
    }

    /// The number of bytes, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        BigInt::from(self.0.len()).into()
    }

    /// Append `other`, as `a + b` does.
    ///
    /// # Errors
    /// Raises a memory error for a result that does not fit in memory.
    pub fn concat(&self, other: &Self) -> Result<Self> {
        if other.0.is_empty() {
            return Ok(self.clone());
        }
        if self.0.is_empty() {
            return Ok(other.clone());
        }
        let length = self.0.len().checked_add(other.0.len()).ok_or(MEMORY)?;
        let mut out = Vec::new();
        out.try_reserve_exact(length).map_err(|_| MEMORY)?;
        out.extend_from_slice(&self.0);
        out.extend_from_slice(&other.0);
        Ok(Self(out.into()))
    }

    /// Repeat the bytes `count` times, as `b * n` does.
    ///
    /// # Errors
    /// Raises an overflow error for a count outside the index range or a
    /// result longer than the index range, and a memory error for a result
    /// that does not fit in memory.
    pub fn repeat(&self, count: &PyInt) -> Result<Self> {
        let count = repeat::count(count)?;
        if count == 1 {
            return Ok(self.clone());
        }
        if count != 0 && self.0.len() > isize::MAX.unsigned_abs() / count {
            return Err(raise!(OverflowError, "repeated bytes are too long"));
        }
        Ok(Self(repeat::repeat(&self.0, count)?.into()))
    }

    /// Read a byte as an integer, counting from the end for negative
    /// indices.
    ///
    /// # Errors
    /// Raises an index error outside the bytes.
    pub fn get(&self, index: &PyInt) -> Result<PyInt> {
        const ERROR: Exception = Exception::new(ExceptionKind::IndexError, "index out of range");
        position(index, self.0.len())
            .map(|i| integer(self.0[i]))
            .ok_or(ERROR)
    }

    /// The bytes a slice selects.
    #[must_use]
    pub fn slice(&self, slice: Slice) -> Self {
        let indices = slice.indices(self.0.len());
        if indices.step == 1 && indices.len == self.0.len() {
            return self.clone();
        }
        Self(indices.positions().map(|i| self.0[i]).collect())
    }

    /// Report whether the bytes contain the integer or the subsequence
    /// `value`, as Python's `in` does.
    ///
    /// # Errors
    /// Raises a value error for an integer outside `range(256)`, and a type
    /// error for any other kind.
    pub fn contains(&self, value: &Value) -> Result<bool> {
        let number = match value {
            Value::Bytes(needle) => {
                let needle = &needle.0;
                return Ok(needle.is_empty()
                    || self
                        .0
                        .windows(needle.len())
                        .any(|window| *window == **needle));
            }
            Value::Bool(value) => i64::from(*value),
            Value::Int(value) => value.small().unwrap_or(-1),
            other => {
                return Err(raise!(
                    TypeError,
                    "a bytes-like object is required, not '{}'",
                    other.type_name()
                ));
            }
        };
        let byte = u8::try_from(number)
            .map_err(|_| raise!(ValueError, "byte must be in range(0, 256)"))?;
        Ok(self.0.contains(&byte))
    }

    /// Order the bytes against others, as Python's `<`, `<=`, `>` and `>=`
    /// do.
    #[must_use]
    pub fn compare(&self, other: &Self, op: Order) -> bool {
        op.holds(self.cmp(other))
    }

    /// Iterate over the bytes as integers.
    pub fn integers(self) -> impl Iterator<Item = PyInt> {
        (0..self.0.len()).map(move |i| integer(self.0[i]))
    }

    /// Format the bytes as the literal that Python's `str` and `repr` show.
    #[must_use]
    pub fn to_str(&self) -> String {
        let quote = if self.0.contains(&b'\'') && !self.0.contains(&b'"') {
            '"'
        } else {
            '\''
        };
        let mut out = String::with_capacity(self.0.len() + 3);
        out.push('b');
        out.push(quote);
        for &byte in self.0.iter() {
            match char::from(byte) {
                '\\' => out.push_str("\\\\"),
                '\t' => out.push_str("\\t"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                c if c == quote => {
                    out.push('\\');
                    out.push(c);
                }
                c @ ' '..='~' => out.push(c),
                _ => write!(out, "\\x{byte:02x}").expect("writing to a String succeeds"),
            }
        }
        out.push(quote);
        out
    }

    pub(crate) fn contents(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn elements(&self) -> Vec<Value> {
        self.0
            .iter()
            .map(|&byte| Value::Int(integer(byte)))
            .collect()
    }
}

fn integer(byte: u8) -> PyInt {
    PyInt::from(i64::from(byte))
}
