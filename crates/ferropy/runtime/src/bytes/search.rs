//! Methods that find, count and replace parts of `bytes`.

use std::slice;

use memchr::memmem;
use num_bigint::BigInt;

use super::{Buffer, PyBytes, byte, not_bytes};
use crate::{Exception, ExceptionKind, PyInt, Result, Slice, Value};

const MISSING: Exception = Exception::new(ExceptionKind::ValueError, "subsection not found");

impl PyBytes {
    // Search the part of the bytes that `within` selects with `search`, for
    // the bytes or the integer `needle`.
    fn search<T>(
        &self,
        needle: &Value,
        within: Slice,
        search: impl Fn(&[u8], &[u8]) -> Option<T>,
    ) -> Result<Option<(usize, T)>> {
        let number;
        let needle = if let Value::Bytes(needle) = needle {
            &needle.0
        } else {
            number = byte(needle)?.ok_or_else(|| not_bytes(needle))?;
            slice::from_ref(&number)
        };
        Ok(within.window(self.0.len()).and_then(|window| {
            let start = window.start;
            Some((start, search(&self.0[window], needle)?))
        }))
    }

    /// The first position of `needle`, or -1.
    ///
    /// # Errors
    /// Raises a value error for an integer outside `range(256)`, and a type
    /// error for a needle that is neither an integer nor bytes.
    pub fn find(&self, needle: &Value, within: Slice) -> Result<PyInt> {
        Ok(position(self.search(needle, within, memmem::find)?).unwrap_or(PyInt::from(-1)))
    }

    /// The last position of `needle`, or -1.
    ///
    /// # Errors
    /// Raises the errors that [`Self::find`] does.
    pub fn rfind(&self, needle: &Value, within: Slice) -> Result<PyInt> {
        Ok(position(self.search(needle, within, memmem::rfind)?).unwrap_or(PyInt::from(-1)))
    }

    /// The first position of `needle`.
    ///
    /// # Errors
    /// Raises a value error where [`Self::find`] gives -1, and the errors
    /// that it does.
    pub fn index(&self, needle: &Value, within: Slice) -> Result<PyInt> {
        position(self.search(needle, within, memmem::find)?).ok_or(MISSING)
    }

    /// The last position of `needle`.
    ///
    /// # Errors
    /// Raises the errors that [`Self::index`] does.
    pub fn rindex(&self, needle: &Value, within: Slice) -> Result<PyInt> {
        position(self.search(needle, within, memmem::rfind)?).ok_or(MISSING)
    }

    /// Count the occurrences of `needle` that do not overlap.
    ///
    /// # Errors
    /// Raises the errors that [`Self::find`] does.
    pub fn count(&self, needle: &Value, within: Slice) -> Result<PyInt> {
        let count = self.search(needle, within, |part, needle| {
            Some(memmem::find_iter(part, needle).count())
        })?;
        Ok(size(count.map_or(0, |(_, count)| count)))
    }

    /// Report whether the bytes start with `prefix` or with one of a tuple
    /// of prefixes.
    ///
    /// # Errors
    /// Raises a type error for a prefix that is not bytes.
    pub fn startswith(&self, prefix: &Value, within: Slice) -> Result<bool> {
        self.affixed(prefix, within, <[u8]>::starts_with)
    }

    /// Report whether the bytes end with `suffix` or with one of a tuple of
    /// suffixes.
    ///
    /// # Errors
    /// Raises a type error for a suffix that is not bytes.
    pub fn endswith(&self, suffix: &Value, within: Slice) -> Result<bool> {
        self.affixed(suffix, within, <[u8]>::ends_with)
    }

    fn affixed(
        &self,
        affix: &Value,
        within: Slice,
        test: impl Fn(&[u8], &[u8]) -> bool,
    ) -> Result<bool> {
        let part = within.window(self.0.len()).map(|window| &self.0[window]);
        let matches = |affix: &Value| match affix {
            Value::Bytes(affix) => Ok(part.is_some_and(|part| test(part, &affix.0))),
            other => Err(not_bytes(other)),
        };
        let Value::Tuple(affixes) = affix else {
            return matches(affix);
        };
        for affix in affixes.clone() {
            if matches(&affix)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Remove `prefix` from the start, if it is there.
    #[must_use]
    pub fn removeprefix(&self, prefix: &Self) -> Self {
        self.0
            .strip_prefix(&*prefix.0)
            .map_or_else(|| self.clone(), |rest| self.part(rest))
    }

    /// Remove `suffix` from the end, if it is there.
    #[must_use]
    pub fn removesuffix(&self, suffix: &Self) -> Self {
        self.0
            .strip_suffix(&*suffix.0)
            .map_or_else(|| self.clone(), |rest| self.part(rest))
    }

    /// Replace the first `count` occurrences of `old` with `new`, or all of
    /// them for a negative count. Empty bytes occur before each byte and at
    /// the end.
    ///
    /// # Errors
    /// Raises an overflow error for a count outside the index range, and a
    /// memory error for a result that does not fit in memory.
    pub fn replace(&self, old: &Self, new: &Self, count: &PyInt) -> Result<Self> {
        let limit = usize::try_from(count.index()?).unwrap_or(usize::MAX);
        let mut out = Buffer::default();
        let mut end = 0;
        for start in memmem::find_iter(&self.0, &old.0).take(limit) {
            out.extend(&self.0[end..start])?;
            out.extend(&new.0)?;
            end = start + old.0.len();
        }
        if end == 0 && out.0.is_empty() {
            return Ok(self.clone());
        }
        out.extend(&self.0[end..])?;
        Ok(out.into())
    }

    // Copy a part of the bytes, or share all of them.
    pub(super) fn part(&self, part: &[u8]) -> Self {
        if part.len() == self.0.len() {
            self.clone()
        } else {
            Self(part.into())
        }
    }
}

fn position(found: Option<(usize, usize)>) -> Option<PyInt> {
    found.map(|(start, position)| size(start + position))
}

fn size(count: usize) -> PyInt {
    BigInt::from(count).into()
}
