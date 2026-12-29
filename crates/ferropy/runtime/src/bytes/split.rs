//! Methods that take `bytes` apart, and `join`, which puts them together.

use std::iter;

use memchr::memmem;

use super::{Buffer, PyBytes, is_space, not_bytes};
use crate::{Exception, ExceptionKind, PyInt, PyList, PyTuple, Result, Source, Value};

const EMPTY: Exception = Exception::new(ExceptionKind::ValueError, "empty separator");

impl PyBytes {
    /// Split on `separator`, or on runs of whitespace without one, at most
    /// `limit` times unless it is negative.
    ///
    /// # Errors
    /// Raises a value error for an empty separator, and an overflow error for
    /// a limit outside the index range.
    pub fn split(&self, separator: Option<&Self>, limit: &PyInt) -> Result<PyList> {
        let limit = splits(limit)?;
        let mut parts = Vec::new();
        let mut rest = &*self.0;
        if let Some(separator) = separator {
            let separator = separator.nonempty()?;
            let mut end = 0;
            for start in memmem::find_iter(&self.0, separator).take(limit) {
                parts.push(self.part(&self.0[end..start]));
                end = start + separator.len();
            }
            parts.push(self.part(&self.0[end..]));
            return Ok(list(parts));
        }
        for _ in 0..limit {
            rest = trim_start(rest, is_space);
            if rest.is_empty() {
                break;
            }
            let word = rest.iter().position(|&byte| is_space(byte));
            let (part, tail) = rest.split_at(word.unwrap_or(rest.len()));
            parts.push(self.part(part));
            rest = tail;
        }
        rest = trim_start(rest, is_space);
        if !rest.is_empty() {
            parts.push(self.part(rest));
        }
        Ok(list(parts))
    }

    /// Split as [`Self::split`] does, but from the end.
    ///
    /// # Errors
    /// Raises the errors that [`Self::split`] does.
    pub fn rsplit(&self, separator: Option<&Self>, limit: &PyInt) -> Result<PyList> {
        let limit = splits(limit)?;
        let mut parts = Vec::new();
        let mut rest = &*self.0;
        if let Some(separator) = separator {
            let separator = separator.nonempty()?;
            for start in memmem::rfind_iter(&self.0, separator).take(limit) {
                parts.push(self.part(&rest[start + separator.len()..]));
                rest = &rest[..start];
            }
            parts.push(self.part(rest));
            parts.reverse();
            return Ok(list(parts));
        }
        for _ in 0..limit {
            rest = trim_end(rest, is_space);
            if rest.is_empty() {
                break;
            }
            let space = rest.iter().rposition(|&byte| is_space(byte));
            let (head, part) = rest.split_at(space.map_or(0, |space| space + 1));
            parts.push(self.part(part));
            rest = head;
        }
        rest = trim_end(rest, is_space);
        if !rest.is_empty() {
            parts.push(self.part(rest));
        }
        parts.reverse();
        Ok(list(parts))
    }

    /// Split at line boundaries, which the lines keep if `keep` is set.
    #[must_use]
    pub fn splitlines(&self, keep: bool) -> PyList {
        let mut rest = &*self.0;
        let lines = iter::from_fn(|| {
            if rest.is_empty() {
                return None;
            }
            let length = memchr::memchr2(b'\n', b'\r', rest).unwrap_or(rest.len());
            let ending = match &rest[length..] {
                [b'\r', b'\n', ..] => 2,
                [] => 0,
                _ => 1,
            };
            let line = &rest[..if keep { length + ending } else { length }];
            rest = &rest[length + ending..];
            Some(Value::Bytes(self.part(line)))
        });
        PyList::new(lines.collect())
    }

    /// The parts before, at and after the first `separator`.
    ///
    /// # Errors
    /// Raises a value error for an empty separator.
    pub fn partition(&self, separator: &Self) -> Result<PyTuple> {
        let found = memmem::find(&self.0, separator.nonempty()?);
        Ok(self
            .parts(found, separator)
            .unwrap_or_else(|| tuple([self.clone(), Self::default(), Self::default()])))
    }

    /// The parts before, at and after the last `separator`.
    ///
    /// # Errors
    /// Raises a value error for an empty separator.
    pub fn rpartition(&self, separator: &Self) -> Result<PyTuple> {
        let found = memmem::rfind(&self.0, separator.nonempty()?);
        Ok(self
            .parts(found, separator)
            .unwrap_or_else(|| tuple([Self::default(), Self::default(), self.clone()])))
    }

    fn parts(&self, found: Option<usize>, separator: &Self) -> Option<PyTuple> {
        let start = found?;
        Some(tuple([
            self.part(&self.0[..start]),
            separator.clone(),
            self.part(&self.0[start + separator.0.len()..]),
        ]))
    }

    // The contents of a separator.
    fn nonempty(&self) -> Result<&[u8]> {
        if self.0.is_empty() {
            Err(EMPTY)
        } else {
            Ok(&self.0)
        }
    }

    /// Remove the bytes in `characters`, or whitespace without them, from
    /// both ends.
    #[must_use]
    pub fn strip(&self, characters: Option<&Self>) -> Self {
        let stripped = strips(characters);
        self.part(trim_end(trim_start(&self.0, &stripped), &stripped))
    }

    /// Strip the start, as [`Self::strip`] does.
    #[must_use]
    pub fn lstrip(&self, characters: Option<&Self>) -> Self {
        self.part(trim_start(&self.0, strips(characters)))
    }

    /// Strip the end, as [`Self::strip`] does.
    #[must_use]
    pub fn rstrip(&self, characters: Option<&Self>) -> Self {
        self.part(trim_end(&self.0, strips(characters)))
    }

    /// Join the bytes that `source` gives with these between them.
    ///
    /// # Errors
    /// Raises a type error for an item that is not bytes, a memory error for
    /// a result that does not fit in memory, and an error that the source
    /// raises.
    pub fn join(&self, source: Source) -> Result<Self> {
        // Like CPython, read every item before checking the first.
        let list = source.into_list()?;
        let mut out = Buffer::default();
        for (index, item) in list.items().iter().enumerate() {
            let Value::Bytes(item) = item else {
                return Err(not_bytes(item));
            };
            if index > 0 {
                out.extend(&self.0)?;
            }
            out.extend(&item.0)?;
        }
        Ok(out.into())
    }
}

// How often a limit lets `split` split.
fn splits(limit: &PyInt) -> Result<usize> {
    Ok(usize::try_from(limit.index()?).unwrap_or(usize::MAX))
}

// The bytes that `strip` removes.
fn strips(characters: Option<&PyBytes>) -> impl Fn(u8) -> bool {
    move |byte| characters.map_or_else(|| is_space(byte), |bytes| bytes.0.contains(&byte))
}

fn trim_start(bytes: &[u8], test: impl Fn(u8) -> bool) -> &[u8] {
    let start = bytes.iter().position(|&byte| !test(byte));
    &bytes[start.unwrap_or(bytes.len())..]
}

fn trim_end(bytes: &[u8], test: impl Fn(u8) -> bool) -> &[u8] {
    let last = bytes.iter().rposition(|&byte| !test(byte));
    &bytes[..last.map_or(0, |last| last + 1)]
}

fn list(parts: Vec<PyBytes>) -> PyList {
    PyList::new(parts.into_iter().map(Value::Bytes).collect())
}

fn tuple(parts: [PyBytes; 3]) -> PyTuple {
    PyTuple::new(parts.map(Value::Bytes).into())
}
