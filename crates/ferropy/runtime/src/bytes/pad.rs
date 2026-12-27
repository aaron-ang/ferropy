//! Methods that pad `bytes` to a width.

use super::{Buffer, PyBytes};
use crate::{PyInt, Result, raise};

impl PyBytes {
    // Add `left` bytes before these and `right` after them.
    fn pad(&self, left: usize, right: usize, fill: u8) -> Result<Self> {
        if left == 0 && right == 0 {
            return Ok(self.clone());
        }
        let mut out = Buffer::default();
        out.fill(fill, left)?;
        out.extend(&self.0)?;
        out.fill(fill, right)?;
        Ok(out.into())
    }

    // How many bytes these lack to be `width` long.
    fn lacks(&self, width: &PyInt) -> Result<usize> {
        let width = usize::try_from(width.index()?).unwrap_or(0);
        Ok(width.saturating_sub(self.0.len()))
    }

    // The byte that a fill argument holds.
    fn fill(&self) -> Result<u8> {
        match *self.0 {
            [byte] => Ok(byte),
            _ => Err(raise!(
                TypeError,
                "the fill character must be a byte string of length 1"
            )),
        }
    }

    /// Pad both sides with `fill`.
    ///
    /// # Errors
    /// Raises an overflow error for a width outside the index range, a type
    /// error for a fill that is not one byte, and a memory error for a result
    /// that does not fit in memory.
    pub fn center(&self, width: &PyInt, fill: &Self) -> Result<Self> {
        let (lacks, fill) = (self.lacks(width)?, fill.fill()?);
        // `CPython` puts the odd byte on the left where the width is odd.
        let left = lacks / 2 + usize::from(lacks % 2 == 1 && self.0.len().is_multiple_of(2));
        self.pad(left, lacks - left, fill)
    }

    /// Pad the end with `fill`.
    ///
    /// # Errors
    /// Raises the errors that [`Self::center`] does.
    pub fn ljust(&self, width: &PyInt, fill: &Self) -> Result<Self> {
        let (lacks, fill) = (self.lacks(width)?, fill.fill()?);
        self.pad(0, lacks, fill)
    }

    /// Pad the start with `fill`.
    ///
    /// # Errors
    /// Raises the errors that [`Self::center`] does.
    pub fn rjust(&self, width: &PyInt, fill: &Self) -> Result<Self> {
        let (lacks, fill) = (self.lacks(width)?, fill.fill()?);
        self.pad(lacks, 0, fill)
    }

    /// Pad the start with zeros, after a sign.
    ///
    /// # Errors
    /// Raises an overflow error for a width outside the index range, and a
    /// memory error for a result that does not fit in memory.
    pub fn zfill(&self, width: &PyInt) -> Result<Self> {
        let lacks = self.lacks(width)?;
        if lacks == 0 {
            return Ok(self.clone());
        }
        let sign = usize::from(matches!(*self.0, [b'+' | b'-', ..]));
        let (sign, digits) = self.0.split_at(sign);
        let mut out = Buffer::default();
        out.extend(sign)?;
        out.fill(b'0', lacks)?;
        out.extend(digits)?;
        Ok(out.into())
    }

    /// Replace each tab with spaces up to the next multiple of `size` in its
    /// line, or remove it where the size is not positive.
    ///
    /// # Errors
    /// Raises an overflow error for a size outside the range of a C `int`,
    /// and a memory error for a result that does not fit in memory.
    pub fn expandtabs(&self, size: &PyInt) -> Result<Self> {
        let size = usize::try_from(size.c_int()?).unwrap_or(0);
        let mut out = Buffer::default();
        let mut column = 0;
        for &byte in self.0.iter() {
            if byte == b'\t' {
                if size > 0 {
                    let spaces = size - column % size;
                    out.fill(b' ', spaces)?;
                    column += spaces;
                }
            } else {
                out.push(byte)?;
                column = if matches!(byte, b'\n' | b'\r') {
                    0
                } else {
                    column + 1
                };
            }
        }
        Ok(out.into())
    }
}
