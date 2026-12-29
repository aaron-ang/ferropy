//! Python slices of sequences, as `CPython`'s `PySlice_Unpack` and
//! `PySlice_AdjustIndices` compute them.

use std::ops::Range;

use num_traits::Signed;

use crate::{PyInt, Result, raise};

/// The bounds of a slice such as `xs[lower:upper:step]`, with omitted
/// bounds as `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slice {
    lower: Option<isize>,
    upper: Option<isize>,
    step: isize,
}

/// The positions a slice selects in a sequence of a given length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Indices {
    pub(crate) first: isize,
    pub(crate) step: isize,
    pub(crate) len: usize,
}

// Bounds beyond the address space select the same positions as the largest
// representable ones, so `CPython` clamps them.
fn clamp(bound: &PyInt) -> isize {
    match bound.small() {
        Some(n) => isize::try_from(n).unwrap_or(if n < 0 { isize::MIN } else { isize::MAX }),
        None if bound.big().is_some_and(Signed::is_negative) => isize::MIN,
        None => isize::MAX,
    }
}

// Negating the result must not overflow.
fn stride(step: Option<isize>) -> Result<isize> {
    match step {
        None => Ok(1),
        Some(0) => Err(raise!(ValueError, "slice step cannot be zero")),
        Some(n) => Ok(n.max(-isize::MAX)),
    }
}

/// The positions that `index(value, start, stop)` searches in a sequence of
/// `len` elements, which can reach beyond its end.
pub(crate) fn span(start: Option<&PyInt>, stop: Option<&PyInt>, len: usize) -> Range<usize> {
    let position = |bound: &PyInt| {
        let bound = clamp(bound);
        if bound < 0 {
            len.saturating_sub(bound.unsigned_abs())
        } else {
            bound.unsigned_abs()
        }
    };
    start.map_or(0, position)..stop.map_or(usize::MAX, position)
}

impl Slice {
    /// Evaluate a slice's bounds.
    ///
    /// # Errors
    /// Raises a value error for a zero step.
    pub fn new(lower: Option<PyInt>, upper: Option<PyInt>, step: Option<PyInt>) -> Result<Self> {
        Ok(Self {
            lower: lower.map(|n| clamp(&n)),
            upper: upper.map(|n| clamp(&n)),
            step: stride(step.map(|n| clamp(&n)))?,
        })
    }

    /// Evaluate a slice's step, which Python does before it converts the
    /// bounds.
    ///
    /// # Errors
    /// Raises a value error for a zero step.
    pub fn step(step: Option<&PyInt>) -> Result<isize> {
        stride(step.map(clamp))
    }

    // Report whether the slice has neither bound.
    pub(crate) fn is_open(self) -> bool {
        self.lower.is_none() && self.upper.is_none()
    }

    /// The part of a sequence that a method such as `find` searches, or
    /// `None` where it starts after its end, which not even an empty
    /// sequence matches. The step has no effect.
    pub(crate) fn window(self, len: usize) -> Option<Range<usize>> {
        let bound = |n: isize| {
            if n < 0 {
                len.saturating_sub(n.unsigned_abs())
            } else {
                n.unsigned_abs()
            }
        };
        let start = self.lower.map_or(0, bound);
        let end = self.upper.map_or(len, bound).min(len);
        (start <= end).then_some(start..end)
    }

    pub(crate) fn indices(self, len: usize) -> Indices {
        let length = isize::try_from(len).expect("a sequence fits in the address space");
        let step = self.step;
        let adjust = |bound: Option<isize>, omitted: isize| match bound {
            None => omitted,
            Some(n) if n < 0 && n + length < 0 => {
                if step < 0 {
                    -1
                } else {
                    0
                }
            }
            Some(n) if n < 0 => n + length,
            Some(n) if n >= length => {
                if step < 0 {
                    length - 1
                } else {
                    length
                }
            }
            Some(n) => n,
        };
        let (begin, end) = if step < 0 {
            (adjust(self.lower, length - 1), adjust(self.upper, -1))
        } else {
            (adjust(self.lower, 0), adjust(self.upper, length))
        };
        let count = if step < 0 && end < begin {
            (begin - end - 1) / -step + 1
        } else if step > 0 && begin < end {
            (end - begin - 1) / step + 1
        } else {
            0
        };
        Indices {
            first: begin,
            step,
            len: count.unsigned_abs(),
        }
    }
}

impl Indices {
    /// The selected positions, in order.
    pub(crate) fn positions(self) -> impl Iterator<Item = usize> {
        (0..self.len).map(move |i| {
            let i = isize::try_from(i).expect("a count fits in the address space");
            (self.first + i * self.step).unsigned_abs()
        })
    }
}
