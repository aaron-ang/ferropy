//! Sequence repetition, as `CPython`'s `list_repeat`, `tuple_repeat` and
//! `unicode_repeat` compute it.

use crate::{PyInt, Result, format::MEMORY};

/// Convert a repeat count as `PyNumber_AsSsize_t` does. A negative count
/// repeats zero times.
pub(crate) fn count(count: &PyInt) -> Result<usize> {
    Ok(usize::try_from(count.index()?).unwrap_or(0))
}

/// Repeat `items` `count` times, raising `MemoryError` when the result does
/// not fit in memory.
pub(crate) fn repeat<T: Clone>(items: &[T], count: usize) -> Result<Vec<T>> {
    if items.is_empty() || count == 0 {
        return Ok(Vec::new());
    }
    let total = items
        .len()
        .checked_mul(count)
        .filter(|&total| isize::try_from(total).is_ok())
        .ok_or(MEMORY)?;
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| MEMORY)?;
    for _ in 0..count {
        out.extend_from_slice(items);
    }
    Ok(out)
}
