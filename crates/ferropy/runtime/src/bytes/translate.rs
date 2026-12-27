//! Translation tables of `bytes`.

use super::PyBytes;
use crate::{Result, raise};

impl PyBytes {
    /// Remove the bytes in `delete`, then map the others through `table`,
    /// which holds the replacement of each of the 256 bytes.
    ///
    /// # Errors
    /// Raises a value error for a table of another length.
    pub fn translate(&self, table: Option<&Self>, delete: &Self) -> Result<Self> {
        if table.is_some_and(|table| table.0.len() != 256) {
            return Err(raise!(
                ValueError,
                "translation table must be 256 characters long"
            ));
        }
        let mut deleted = [false; 256];
        for &byte in delete.0.iter() {
            deleted[usize::from(byte)] = true;
        }
        Ok(Self(
            self.0
                .iter()
                .filter(|&&byte| !deleted[usize::from(byte)])
                .map(|&byte| table.map_or(byte, |table| table.0[usize::from(byte)]))
                .collect(),
        ))
    }

    /// Make a table that maps each byte of `from` to the byte at the same
    /// position of `to`.
    ///
    /// # Errors
    /// Raises a value error where the lengths differ.
    pub fn maketrans(from: &Self, to: &Self) -> Result<Self> {
        if from.0.len() != to.0.len() {
            return Err(raise!(
                ValueError,
                "maketrans arguments must have same length"
            ));
        }
        let mut table = (0..=u8::MAX).collect::<Vec<_>>();
        for (&from, &to) in from.0.iter().zip(to.0.iter()) {
            table[usize::from(from)] = to;
        }
        Ok(Self(table.into()))
    }
}
