//! Python `range` iteration.

use std::{
    iter::{Rev, StepBy},
    mem,
    ops::{self, RangeInclusive},
};

use crate::PyInt;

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
    let (span, width) = if step > 0 {
        (end - start.clone(), forward.clone())
    } else {
        (start.clone() - end, -forward.clone())
    };
    if span <= PyInt::from(0) {
        return range(start.clone(), start, 1);
    }
    let Ok((steps, _)) = (span - PyInt::from(1)).divmod(width) else {
        unreachable!("the width of a range step is not zero")
    };
    let last = start.clone() + steps * forward.clone();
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
