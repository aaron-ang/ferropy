//! Operations on Unicode code points.
use num_bigint::BigInt;

use crate::{PyInt, Result, RuntimeError};

/// Count code points, including combining marks.
#[must_use]
pub fn length(value: &str) -> PyInt {
    BigInt::from(value.chars().count()).into()
}

/// Look up a code point, counting from the end for negative indices.
///
/// # Errors
/// Raises an index error outside the string.
pub fn index(value: &str, index: &PyInt) -> Result<String> {
    let error = RuntimeError("IndexError: string index out of range");
    let n = index.small().ok_or(error)?;
    let position = usize::try_from(n.unsigned_abs()).map_err(|_| error)?;
    if n < 0 {
        value.chars().rev().nth(position - 1)
    } else {
        value.chars().nth(position)
    }
    .map(|c| c.to_string())
    .ok_or(error)
}
