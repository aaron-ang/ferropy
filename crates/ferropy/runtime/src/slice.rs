//! Python slices of sequences, as `CPython`'s `PySlice_Unpack` and
//! `PySlice_AdjustIndices` compute them.

use std::{ops::Range, rc::Rc};

use num_traits::{Signed, Zero};

use crate::{Order, PyInt, PyTuple, Result, Value, compare, raise, repr, value};

/// A first-class Python `slice` object, holding its `start`, `stop` and `step`
/// attributes as arbitrary Python values.
#[derive(Debug, Clone)]
pub struct PySlice(Rc<[Value; 3]>);

impl PySlice {
    /// Construct a `slice(start, stop, step)` object.
    #[must_use]
    pub fn new(lower: Value, upper: Value, step: Value) -> Self {
        Self(Rc::new([lower, upper, step]))
    }

    /// The `start` attribute of the slice.
    #[must_use]
    pub fn start(&self) -> Value {
        self.0[0].clone()
    }

    /// The `stop` attribute of the slice.
    #[must_use]
    pub fn stop(&self) -> Value {
        self.0[1].clone()
    }

    /// The `step` attribute of the slice.
    #[must_use]
    pub fn step(&self) -> Value {
        self.0[2].clone()
    }

    /// The `[start, stop, step]` fields of the slice.
    #[must_use]
    pub(crate) fn values(&self) -> &[Value; 3] {
        &self.0
    }

    /// Whether two handles point to the same slice object.
    #[must_use]
    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// An address that identifies this slice object for cycle detection.
    #[must_use]
    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    /// Move any nested containers out of this slice if this is the last handle.
    pub(crate) fn take_unique(&mut self, pending: &mut Vec<Value>) {
        if let Some(values) = Rc::get_mut(&mut self.0) {
            value::take_containers(values.iter_mut(), pending);
        }
    }

    /// Convert the slice's bounds to integer indices for slicing a `range`,
    /// converting `step`, `start`, and `stop` in `CPython`'s order.
    ///
    /// # Errors
    /// Raises `TypeError` if a non-`None` bound is not an integer or index.
    pub fn int_bounds(&self) -> Result<(Option<PyInt>, Option<PyInt>, Option<PyInt>)> {
        let step = slice_index(&self.0[2])?;
        let lower = slice_index(&self.0[0])?;
        let upper = slice_index(&self.0[1])?;
        Ok((lower, upper, step))
    }

    /// Convert the slice's bounds to a clamped [`Slice`] for a built-in
    /// sequence, converting `step`, `start`, and `stop` in `CPython`'s order.
    ///
    /// # Errors
    /// Raises `TypeError` if a non-`None` bound is not an integer or index,
    /// and `ValueError` if `step` is zero.
    pub fn to_slice(&self) -> Result<Slice> {
        let step = slice_index(&self.0[2])?;
        let step = stride(step.as_ref().map(clamp))?;
        let lower = slice_index(&self.0[0])?.map(|n| clamp(&n));
        let upper = slice_index(&self.0[1])?.map(|n| clamp(&n));
        Ok(Slice { lower, upper, step })
    }

    /// Compute `(start, stop, step)` adjusted for a sequence of `length`, as
    /// `slice.indices(length)` does.
    ///
    /// # Errors
    /// Raises `ValueError` if `length` is negative or `step` is zero, and
    /// `TypeError` if a non-`None` bound is not an integer or index.
    pub fn indices(&self, length: &PyInt) -> Result<PyTuple> {
        let zero = PyInt::from(0);
        if length < &zero {
            return Err(raise!(ValueError, "length should not be negative"));
        }
        let one = PyInt::from(1);
        let step = slice_index(&self.0[2])?.unwrap_or_else(|| one.clone());
        if step.is_zero() {
            return Err(raise!(ValueError, "slice step cannot be zero"));
        }
        let start_bound = slice_index(&self.0[0])?;
        let stop_bound = slice_index(&self.0[1])?;
        let neg = step < zero;
        let lower = if neg { PyInt::from(-1) } else { zero.clone() };
        let upper = if neg {
            length.clone() - one
        } else {
            length.clone()
        };
        let adjust = |bound: Option<PyInt>, omitted: &PyInt| match bound {
            None => omitted.clone(),
            Some(mut n) => {
                if n < zero {
                    n = n + length.clone();
                    if n < lower {
                        n = lower.clone();
                    }
                } else if n > upper {
                    n = upper.clone();
                }
                n
            }
        };
        let (begin, end) = if neg {
            (adjust(start_bound, &upper), adjust(stop_bound, &lower))
        } else {
            (adjust(start_bound, &lower), adjust(stop_bound, &upper))
        };
        Ok(PyTuple::new(vec![
            Value::Int(begin),
            Value::Int(end),
            Value::Int(step),
        ]))
    }

    /// Format the slice as `repr(s)`.
    ///
    /// # Errors
    /// Raises what formatting any bound's `__repr__` raises.
    pub fn to_str(&self) -> Result<String> {
        repr::render(&Value::Slice(self.clone()))
    }

    /// Compare two slices for equality as Python's `==` does.
    ///
    /// # Errors
    /// Raises what comparing any bound raises.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(&Value::Slice(self.clone()), &Value::Slice(other.clone()))
    }

    /// Compare two slices with an ordering operator (`<`, `<=`, `>`, `>=`).
    ///
    /// # Errors
    /// Raises what comparing any bound raises, or `TypeError` for unordered bounds.
    pub fn compare(&self, other: &Self, op: Order) -> Result<bool> {
        compare::order(
            &Value::Slice(self.clone()),
            &Value::Slice(other.clone()),
            op,
        )
    }
}

impl Drop for PySlice {
    fn drop(&mut self) {
        let mut pending = Vec::new();
        self.take_unique(&mut pending);
        if !pending.is_empty() {
            value::release(pending);
        }
    }
}

fn slice_index(value: &Value) -> Result<Option<PyInt>> {
    match value {
        Value::None => Ok(None),
        other => other.index().map(Some),
    }
}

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
