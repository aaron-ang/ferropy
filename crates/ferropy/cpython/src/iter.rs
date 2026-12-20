//! The steps of `for` loops whose iterable ty proves, which skip the
//! iterator object when the iterable is one that the loop can step itself.

use pyo3::{
    Bound, PyAny, PyResult,
    types::{PyAnyMethods as _, PyIterator, PyRange},
};

use crate::int::Int;

/// The items of `range(...)`: counted natively, or taken from the range
/// object's iterator.
pub struct Range<'py>(Steps<'py>);

enum Steps<'py> {
    // The next item, how many remain and the step between them.
    Count {
        next: i64,
        remaining: u64,
        step: i64,
    },
    Iter(Bound<'py, PyIterator>),
}

impl<'py> Range<'py> {
    /// Count the items that `callee(*bounds)` would give, with `bounds` as
    /// `range` takes them, when `callee` is the builtin `range`, every bound
    /// is an exact `int` that fits in one digit and the step is not 0.
    /// Returns `None` otherwise, and when `bounds` has no item or more than
    /// three, so the caller calls `callee` itself.
    #[inline]
    #[must_use]
    pub fn count(callee: &Bound<'py, PyAny>, bounds: &[&Int<'py>]) -> Option<Self> {
        if !callee.is(callee.py().get_type::<PyRange>()) {
            return None;
        }
        let (begin, end, step) = match bounds {
            [end] => (0, end.fast()?, 1),
            [begin, end] => (begin.fast()?, end.fast()?, 1),
            [begin, end, step] => (begin.fast()?, end.fast()?, step.fast()?),
            _ => return None,
        };
        let (low, high, step) = (i128::from(begin), i128::from(end), i128::from(step));
        let remaining = match step {
            0 => return None,
            1.. if low < high => (high - low - 1) / step + 1,
            ..0 if low > high => (low - high - 1) / -step + 1,
            _ => 0,
        };
        Some(Self(Steps::Count {
            next: begin,
            remaining: u64::try_from(remaining).ok()?,
            step: i64::try_from(step).ok()?,
        }))
    }

    /// Step through `iterator`, the iterator of a range object.
    #[must_use]
    pub fn iterate(iterator: Bound<'py, PyIterator>) -> Self {
        Self(Steps::Iter(iterator))
    }
}

impl<'py> Iterator for Range<'py> {
    type Item = PyResult<Int<'py>>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            Steps::Count {
                next,
                remaining,
                step,
            } => {
                *remaining = remaining.checked_sub(1)?;
                let item = *next;
                // Past the last item the sum may overflow, and is not read.
                *next = next.wrapping_add(*step);
                Some(Ok(Int::from(item)))
            }
            Steps::Iter(iterator) => Some(iterator.next()?.map(Int::from)),
        }
    }
}
