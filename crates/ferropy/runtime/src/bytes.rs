//! Python bytes as immutable shared buffers.

use std::{fmt::Write, rc::Rc};

use memchr::memmem;
use num_bigint::BigInt;

use crate::{
    Exception, ExceptionKind, PyInt, Result, Slice, Source, Value, compare::Order, format::MEMORY,
    object, raise, repeat, value::position,
};

mod case;
mod codec;
mod hex;
mod pad;
mod search;
mod split;
mod translate;

pub use codec::{Encoding, Errors};

/// A Python `bytes`. Its contents never change, so cloning it is not
/// observable.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct PyBytes(Rc<[u8]>);

impl PyBytes {
    /// Make `count` zero bytes, as `bytes(count)` does.
    ///
    /// # Errors
    /// Raises a value error for a negative count, an overflow error for one
    /// outside the index range, and a memory error for a result that does
    /// not fit in memory.
    pub fn zeros(count: &PyInt) -> Result<Self> {
        let count =
            usize::try_from(count.index()?).map_err(|_| raise!(ValueError, "negative count"))?;
        let mut out = Buffer::default();
        out.fill(0, count)?;
        Ok(out.into())
    }

    /// Convert `value`, as `bytes(value)` does for a value of any kind.
    ///
    /// # Errors
    /// Raises a type error for text and for a value that is neither an
    /// integer nor an iterable, and the errors that [`Self::zeros`] and
    /// [`Self::from_source`] do.
    pub fn from_value(value: Value) -> Result<Self> {
        match value {
            Value::Bytes(bytes) => Ok(bytes),
            Value::Bool(flag) => Self::zeros(&i64::from(flag).into()),
            Value::Int(count) => Self::zeros(&count),
            Value::Str(_) => Err(raise!(TypeError, "string argument without an encoding")),
            value => {
                if let Value::Object(object) = &value {
                    match object.index() {
                        Ok(Some(count)) => return Self::zeros(&count),
                        Ok(None) => {}
                        // CPython then tries to iterate over the object.
                        Err(error) if error.is(ExceptionKind::TypeError) => {}
                        Err(error) => return Err(error),
                    }
                    let items = object::object_items(object).map_err(|error| {
                        if error.is(ExceptionKind::TypeError) {
                            let class = object.class().name;
                            raise!(TypeError, "cannot convert '{class}' object to bytes")
                        } else {
                            error
                        }
                    })?;
                    return Self::from_source(Source::fallible(items));
                }
                Self::from_source(Source::fallible(value.iterable()?.iter()))
            }
        }
    }

    /// Collect the integers that `source` gives, as `bytes(source)` does.
    ///
    /// # Errors
    /// Raises a value error for an integer outside `range(256)`, a type
    /// error for any other kind, and an error that the source raises.
    pub fn from_source(mut source: Source) -> Result<Self> {
        let mut out = Buffer::default();
        for item in source.iterate() {
            let item = item?;
            let number = byte(&item)?.ok_or_else(|| {
                raise!(
                    TypeError,
                    "'{}' object cannot be interpreted as an integer",
                    item.type_name()
                )
            })?;
            out.push(number)?;
        }
        Ok(out.into())
    }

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
        if let Value::Bytes(needle) = value {
            return Ok(memmem::find(&self.0, &needle.0).is_some());
        }
        // `CPython` drops the exception of an `__index__` here.
        let number = number_of(value).ok().flatten();
        let byte = in_range(number.ok_or_else(|| not_bytes(value))?)?;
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

impl AsRef<[u8]> for PyBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl From<Buffer> for PyBytes {
    fn from(buffer: Buffer) -> Self {
        Self(buffer.0.into())
    }
}

/// Bytes under construction. They raise a memory error where a `Vec` ends the
/// program.
#[derive(Default)]
struct Buffer(Vec<u8>);

impl Buffer {
    fn reserve(&mut self, count: usize) -> Result<()> {
        self.0.try_reserve(count).map_err(|_| MEMORY)
    }

    fn push(&mut self, byte: u8) -> Result<()> {
        self.fill(byte, 1)
    }

    fn fill(&mut self, byte: u8, count: usize) -> Result<()> {
        self.reserve(count)?;
        self.0.resize(self.0.len() + count, byte);
        Ok(())
    }

    fn extend(&mut self, bytes: &[u8]) -> Result<()> {
        self.reserve(bytes.len())?;
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn integer(byte: u8) -> PyInt {
    PyInt::from(i64::from(byte))
}

// The byte that an integer or an object with `__index__` stands for, or `None`
// for any other kind.
fn byte(value: &Value) -> Result<Option<u8>> {
    number_of(value)?.map(in_range).transpose()
}

// The number that `value` is or that its `__index__` gives, where every number
// outside the range of `i64` is -1, or `None` for any other kind.
fn number_of(value: &Value) -> Result<Option<i64>> {
    let small = |value: &PyInt| value.small().unwrap_or(-1);
    Ok(match value {
        Value::Bool(value) => Some(i64::from(*value)),
        Value::Int(value) => Some(small(value)),
        Value::Object(object) => object.index()?.as_ref().map(small),
        _ => None,
    })
}

fn in_range(number: i64) -> Result<u8> {
    u8::try_from(number).map_err(|_| raise!(ValueError, "byte must be in range(0, 256)"))
}

fn not_bytes(value: &Value) -> Exception {
    raise!(
        TypeError,
        "a bytes-like object is required, not '{}'",
        value.type_name()
    )
}

// The whitespace that `bytes` methods strip and split on.
fn is_space(byte: u8) -> bool {
    byte.is_ascii_whitespace() || byte == b'\x0b'
}

#[cfg(test)]
mod tests;
