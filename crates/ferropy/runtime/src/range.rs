//! Python `range` iteration.

use std::{
    iter::{Rev, StepBy},
    mem,
    ops::{self, RangeInclusive},
};

use num_traits::Zero;

use crate::{PyInt, Result, Value, compare, object};

/// The integers of a Python `range`, in order.
///
/// Bounds that fit in `i64` step natively. Wider bounds step through `PyInt`.
#[derive(Debug, Clone)]
pub struct Range(Steps);

#[derive(Debug, Clone)]
enum Steps {
    Up(StepBy<ops::Range<i64>>),
    Down(StepBy<Rev<RangeInclusive<i64>>>),
    Big {
        cursor: PyInt,
        end: PyInt,
        step: PyInt,
    },
}

/// Iterate `range(start, end, step)`.
///
/// # Panics
/// Panics when `step` is zero. The compiler rejects a zero step.
#[must_use]
pub fn range(start: PyInt, end: PyInt, step: i64) -> Range {
    assert_ne!(step, 0, "range step cannot be zero");
    let stride = usize::try_from(step.unsigned_abs()).ok();
    // `range(start, end, -k)` yields `start, start - k, ...` while above `end`,
    // which is the reversed inclusive range from `end + 1`.
    let low = end.small().and_then(|end| end.checked_add(1));
    let steps = match (start.small(), end.small(), low, stride) {
        (Some(start), Some(end), _, Some(stride)) if step > 0 => {
            Steps::Up((start..end).step_by(stride))
        }
        (Some(start), _, Some(low), Some(stride)) if step < 0 => {
            Steps::Down((low..=start).rev().step_by(stride))
        }
        _ => Steps::Big {
            cursor: start,
            end,
            step: step.into(),
        },
    };
    Range(steps)
}

/// Iterate `reversed(range(start, end, step))`, which starts at the last
/// integer of the range.
///
/// # Panics
/// Panics when `step` is zero. The compiler rejects a zero step.
#[must_use]
pub fn reversed(start: PyInt, end: PyInt, step: i64) -> Range {
    assert_ne!(step, 0, "range step cannot be zero");
    let forward = PyInt::from(step);
    let count = count(start.clone(), end, step);
    if count.is_zero() {
        return range(start.clone(), start, 1);
    }
    let last = start.clone() + (count - PyInt::from(1)) * forward.clone();
    let end = start - forward.clone();
    match step.checked_neg() {
        Some(step) => range(last, end, step),
        None => Range(Steps::Big {
            cursor: last,
            end,
            step: -forward,
        }),
    }
}

// The number of integers in `range(start, end, step)`, for a nonzero step.
fn count(start: PyInt, end: PyInt, step: i64) -> PyInt {
    if !range_truth(&start, &end, step) {
        return PyInt::from(0);
    }
    let forward = PyInt::from(step);
    let (span, width) = if step > 0 {
        (end - start, forward)
    } else {
        (start - end, -forward)
    };
    let Ok((steps, _)) = (span - PyInt::from(1)).divmod(width) else {
        unreachable!("the width of a range step is not zero")
    };
    steps + PyInt::from(1)
}

/// The length of `range(start, end, step)`, as `len` returns it.
///
/// # Errors
/// Raises an overflow error for a length that does not fit a signed 64-bit
/// integer.
///
/// # Panics
/// Panics when `step` is zero. The compiler rejects a zero step.
pub fn range_length(start: PyInt, end: PyInt, step: i64) -> Result<PyInt> {
    assert_ne!(step, 0, "range step cannot be zero");
    let count = count(start, end, step);
    if count.small().is_none() {
        return Err(object::unindexable());
    }
    Ok(count)
}

/// The truth of `range(start, end, step)`, which is false for an empty range.
#[must_use]
pub fn range_truth(start: &PyInt, end: &PyInt, step: i64) -> bool {
    if step > 0 { start < end } else { start > end }
}

/// Report whether `needle` is in `range(start, end, step)`, as `in` does. A
/// number takes constant time. An object is compared with the integers in turn,
/// since its `__eq__` decides.
///
/// # Errors
/// Raises what an `__eq__` of `needle` raises.
///
/// # Panics
/// Panics when `step` is zero. The compiler rejects a zero step.
pub fn range_contains(start: PyInt, end: PyInt, step: i64, needle: &Value) -> Result<bool> {
    if let Value::Object(_) = needle {
        return object::search(range(start, end, step).map(|n| Ok(n.into())), needle);
    }
    assert_ne!(step, 0, "range step cannot be zero");
    // The only integer that can equal a number is its truncated real part.
    // Infinities and NaN have none.
    let Some(Ok(item)) = needle.as_number().map(|number| number.real().truncate()) else {
        return Ok(false);
    };
    let within = if step > 0 {
        start <= item && item < end
    } else {
        end < item && item <= start
    };
    Ok(within
        && compare::equal(&item.clone().into(), needle)?
        && (item - start).modulo(step.into())? == PyInt::from(0))
}

impl Iterator for Range {
    type Item = PyInt;

    #[inline]
    fn next(&mut self) -> Option<PyInt> {
        match &mut self.0 {
            Steps::Up(steps) => steps.next().map(PyInt::from),
            Steps::Down(steps) => steps.next().map(PyInt::from),
            Steps::Big { cursor, end, step } => next_big(cursor, end, step),
        }
    }
}

// Keep arbitrary precision arithmetic out of the native range loop.
#[inline(never)]
fn next_big(cursor: &mut PyInt, end: &PyInt, step: &PyInt) -> Option<PyInt> {
    let more = if *step > PyInt::from(0) {
        &*cursor < end
    } else {
        &*cursor > end
    };
    more.then(|| {
        let next = cursor.clone() + step.clone();
        mem::replace(cursor, next)
    })
}
