//! Python `range` iteration.

use std::{
    iter::{Rev, StepBy},
    mem,
    ops::{self, RangeInclusive},
    rc::Rc,
};

use num_traits::Zero;

use crate::{PyInt, PyTuple, Result, Truth, Value, compare, hash, object, raise};

/// A Python `range` object as a first-class immutable sequence.
#[derive(Debug, Clone)]
pub struct PyRange(Rc<RangeData>);

#[derive(Debug)]
struct RangeData {
    start: PyInt,
    stop: PyInt,
    step: PyInt,
}

impl PyRange {
    /// Construct `range(start, stop, step)`.
    ///
    /// # Errors
    /// Raises `ValueError` when `step` is zero.
    pub fn new(start: PyInt, stop: PyInt, step: PyInt) -> Result<Self> {
        if step.is_zero() {
            return Err(raise!(ValueError, "range() arg 3 must not be zero"));
        }
        Ok(Self(Rc::new(RangeData { start, stop, step })))
    }

    /// Construct `range(stop)`.
    #[must_use]
    pub fn from_stop(stop: PyInt) -> Self {
        Self(Rc::new(RangeData {
            start: PyInt::from(0),
            stop,
            step: PyInt::from(1),
        }))
    }

    /// Construct `range(start, stop)`.
    #[must_use]
    pub fn from_bounds(start: PyInt, stop: PyInt) -> Self {
        Self(Rc::new(RangeData {
            start,
            stop,
            step: PyInt::from(1),
        }))
    }

    /// The `start` attribute.
    #[must_use]
    pub fn start(&self) -> PyInt {
        self.0.start.clone()
    }

    /// The `stop` attribute.
    #[must_use]
    pub fn stop(&self) -> PyInt {
        self.0.stop.clone()
    }

    /// The `step` attribute.
    #[must_use]
    pub fn step(&self) -> PyInt {
        self.0.step.clone()
    }

    /// Exact number of elements in the range.
    #[must_use]
    pub fn count_len(&self) -> PyInt {
        if !self.truth() {
            return PyInt::from(0);
        }
        let (span, width) = if self.0.step > PyInt::from(0) {
            (
                self.0.stop.clone() - self.0.start.clone(),
                self.0.step.clone(),
            )
        } else {
            (
                self.0.start.clone() - self.0.stop.clone(),
                -self.0.step.clone(),
            )
        };
        let Ok((steps, _)) = (span - PyInt::from(1)).divmod(width) else {
            unreachable!("the width of a range step is not zero")
        };
        steps + PyInt::from(1)
    }

    /// Length as `len(r)` returns it.
    ///
    /// # Errors
    /// Raises `OverflowError` when the length does not fit a signed 64-bit integer.
    pub fn len(&self) -> Result<PyInt> {
        let count = self.count_len();
        if count.small().is_none() {
            return Err(object::unindexable());
        }
        Ok(count)
    }

    /// Truthiness of the range (false iff empty).
    #[must_use]
    pub fn truth(&self) -> bool {
        if self.0.step > PyInt::from(0) {
            self.0.start < self.0.stop
        } else {
            self.0.start > self.0.stop
        }
    }

    /// Iterate forward over the range.
    #[must_use]
    pub fn iter(&self) -> Range {
        if let Some(step) = self.0.step.small() {
            return range(self.0.start.clone(), self.0.stop.clone(), step);
        }
        Range(Steps::Big {
            cursor: self.0.start.clone(),
            end: self.0.stop.clone(),
            step: self.0.step.clone(),
        })
    }

    /// Iterate in reverse over the range.
    #[must_use]
    pub fn reversed(&self) -> Range {
        let count = self.count_len();
        if count.is_zero() {
            return range(self.0.start.clone(), self.0.start.clone(), 1);
        }
        let last = self.0.start.clone() + (count - PyInt::from(1)) * self.0.step.clone();
        let end = self.0.start.clone() - self.0.step.clone();
        let rev_step = -self.0.step.clone();
        if let Some(step) = rev_step.small() {
            return range(last, end, step);
        }
        Range(Steps::Big {
            cursor: last,
            end,
            step: rev_step,
        })
    }

    /// Index into the range, as `r[i]` does.
    ///
    /// # Errors
    /// Raises `IndexError` when `index` is out of range.
    pub fn get(&self, index: &PyInt) -> Result<PyInt> {
        let len = self.count_len();
        let idx = if *index < PyInt::from(0) {
            index.clone() + len.clone()
        } else {
            index.clone()
        };
        if idx < PyInt::from(0) || idx >= len {
            return Err(raise!(IndexError, "range object index out of range"));
        }
        Ok(self.0.start.clone() + idx * self.0.step.clone())
    }

    /// Slice the range, as `r[lower:upper:step]` does.
    ///
    /// # Errors
    /// Raises `ValueError` when `step` is zero.
    pub fn slice(
        &self,
        lower: Option<&PyInt>,
        upper: Option<&PyInt>,
        step: Option<&PyInt>,
    ) -> Result<Self> {
        let r_step = step.cloned().unwrap_or_else(|| PyInt::from(1));
        if r_step.is_zero() {
            return Err(raise!(ValueError, "slice step cannot be zero"));
        }
        let len = self.count_len();
        let zero = PyInt::from(0);
        let neg_one = PyInt::from(-1);
        let clamp_bound = |bound: Option<&PyInt>, default: PyInt, min: &PyInt, max: &PyInt| {
            let Some(n) = bound else {
                return default;
            };
            let n = if *n < zero {
                n.clone() + len.clone()
            } else {
                n.clone()
            };
            if n < *min {
                min.clone()
            } else if n > *max {
                max.clone()
            } else {
                n
            }
        };
        let (start_idx, stop_idx) = if r_step > zero {
            (
                clamp_bound(lower, zero.clone(), &zero, &len),
                clamp_bound(upper, len.clone(), &zero, &len),
            )
        } else {
            let last = len.clone() - PyInt::from(1);
            (
                clamp_bound(lower, last.clone(), &neg_one, &last),
                clamp_bound(upper, neg_one.clone(), &neg_one, &last),
            )
        };
        let new_step = self.0.step.clone() * r_step;
        let new_start = self.0.start.clone() + start_idx * self.0.step.clone();
        let new_stop = self.0.start.clone() + stop_idx * self.0.step.clone();
        Ok(Self(Rc::new(RangeData {
            start: new_start,
            stop: new_stop,
            step: new_step,
        })))
    }

    /// Report whether `needle` is in the range, as `needle in r` does.
    ///
    /// # Errors
    /// Raises what an `__eq__` of `needle` raises.
    pub fn contains(&self, needle: &Value) -> Result<bool> {
        if let Value::Object(_) = needle {
            return object::search(self.iter().map(|n| Ok(n.into())), needle);
        }
        let Some(Ok(item)) = needle.as_number().map(|number| number.real().truncate()) else {
            return Ok(false);
        };
        let within = if self.0.step > PyInt::from(0) {
            self.0.start <= item && item < self.0.stop
        } else {
            self.0.stop < item && item <= self.0.start
        };
        Ok(within
            && compare::equal(&item.clone().into(), needle)?
            && (item - self.0.start.clone()).modulo(self.0.step.clone())? == PyInt::from(0))
    }

    /// Count occurrences of `value` in the range, as `r.count(value)` does.
    ///
    /// # Errors
    /// Raises what an `__eq__` of `value` raises.
    pub fn count(&self, value: &Value) -> Result<PyInt> {
        if let Value::Object(_) = value {
            let mut total = PyInt::from(0);
            for item in self.iter() {
                if compare::equal(&item.into(), value)? {
                    total = total + PyInt::from(1);
                }
            }
            return Ok(total);
        }
        Ok(PyInt::from(i64::from(self.contains(value)?)))
    }

    /// Return the index of `value` in the range, as `r.index(value)` does.
    ///
    /// # Errors
    /// Raises `ValueError` when `value` is not in the range, or what `__eq__` raises.
    pub fn index(&self, value: &Value) -> Result<PyInt> {
        if let Value::Object(_) = value {
            let mut idx = PyInt::from(0);
            for item in self.iter() {
                if compare::equal(&item.into(), value)? {
                    return Ok(idx);
                }
                idx = idx + PyInt::from(1);
            }
            return Err(raise!(ValueError, "value is not in range"));
        }
        if !self.contains(value)? {
            return Err(raise!(ValueError, "value is not in range"));
        }
        let Some(Ok(item)) = value.as_number().map(|number| number.real().truncate()) else {
            unreachable!("contains returned true for a non-number");
        };
        let (quotient, _) = (item - self.0.start.clone()).divmod(self.0.step.clone())?;
        Ok(quotient)
    }

    /// Format as Python's `repr(r)`.
    ///
    /// # Errors
    /// Raises `ValueError` if any bound exceeds Python's integer digit limit.
    pub fn repr(&self) -> Result<String> {
        let start = self.0.start.to_str()?;
        let stop = self.0.stop.to_str()?;
        if self.0.step == PyInt::from(1) {
            Ok(format!("range({start}, {stop})"))
        } else {
            let step = self.0.step.to_str()?;
            Ok(format!("range({start}, {stop}, {step})"))
        }
    }

    /// Hash the range consistently with equality.
    #[must_use]
    pub fn hash(&self) -> i64 {
        let len = self.count_len();
        let tuple = if len.is_zero() {
            PyTuple::new(vec![Value::Int(len), Value::None, Value::None])
        } else if len == PyInt::from(1) {
            PyTuple::new(vec![
                Value::Int(len),
                Value::Int(self.0.start.clone()),
                Value::None,
            ])
        } else {
            PyTuple::new(vec![
                Value::Int(len),
                Value::Int(self.0.start.clone()),
                Value::Int(self.0.step.clone()),
            ])
        };
        hash::hash(&Value::Tuple(tuple)).expect("a tuple of ints and None is hashable")
    }
}

impl PartialEq for PyRange {
    fn eq(&self, other: &Self) -> bool {
        let len = self.count_len();
        if len != other.count_len() {
            return false;
        }
        if len.is_zero() {
            return true;
        }
        if self.0.start != other.0.start {
            return false;
        }
        if len == PyInt::from(1) {
            return true;
        }
        self.0.step == other.0.step
    }
}

impl Eq for PyRange {}

impl Truth for PyRange {
    fn truth(&self) -> bool {
        self.truth()
    }
}

impl IntoIterator for PyRange {
    type Item = PyInt;
    type IntoIter = Range;

    fn into_iter(self) -> Range {
        self.iter()
    }
}

impl IntoIterator for &PyRange {
    type Item = PyInt;
    type IntoIter = Range;

    fn into_iter(self) -> Range {
        self.iter()
    }
}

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
