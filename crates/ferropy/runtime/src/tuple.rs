//! Python tuples as immutable shared sequences.

use std::rc::Rc;

use num_bigint::BigInt;

use crate::{
    PyInt, PyList, Result, Slice, Source, Value,
    compare::{self, Order},
    raise, repeat, slice,
    value::{self, position},
};

/// A Python `tuple`. Its elements never change, so cloning it is not observable.
#[derive(Debug, Clone)]
pub struct PyTuple(Rc<[Value]>);

impl PyTuple {
    /// Create a tuple from its elements.
    #[must_use]
    pub fn new(values: Vec<Value>) -> Self {
        Self(values.into())
    }

    /// Collect at most `limit` items of a pass over an iterable.
    ///
    /// # Errors
    /// Raises what iterating raises.
    pub fn collected(items: impl IntoIterator<Item = Result<Value>>, limit: usize) -> Result<Self> {
        Ok(Self(items.into_iter().take(limit).collect::<Result<_>>()?))
    }

    /// The number of elements, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        BigInt::from(self.0.len()).into()
    }

    /// Create a tuple from an iterable, as `tuple(iterable)` does. A tuple
    /// argument is returned as is.
    ///
    /// # Errors
    /// Raises the errors of iterating `source`.
    pub fn from_source(source: Source) -> Result<Self> {
        match source {
            Source::Tuple(tuple) => Ok(tuple),
            other => Ok(Self::new(other.start()?.collect::<Result<Vec<_>>>()?)),
        }
    }

    /// Repeat this tuple `count` times, as `t * n` does.
    ///
    /// # Errors
    /// Raises an overflow error for a count outside the index range and a
    /// memory error for a result that does not fit in memory.
    pub fn repeat(&self, count: &PyInt) -> Result<Self> {
        let count = repeat::count(count)?;
        if count == 1 {
            return Ok(self.clone());
        }
        Ok(Self::new(repeat::repeat(&self.0, count)?))
    }

    /// Build a new tuple of this tuple's elements followed by `other`'s, as
    /// `a + b` does.
    #[must_use]
    pub fn concat(&self, other: &Self) -> Self {
        Self(self.0.iter().chain(other.0.iter()).cloned().collect())
    }

    /// Read an element, counting from the end for negative indices.
    ///
    /// # Errors
    /// Raises an index error outside the tuple.
    pub fn get(&self, index: &PyInt) -> Result<Value> {
        position(index, self.0.len())
            .map(|i| self.0[i].clone())
            .ok_or_else(|| raise!(IndexError, "tuple index out of range"))
    }

    /// The elements a slice selects, as a tuple. Selecting every element
    /// returns this tuple, as `CPython` does.
    #[must_use]
    pub fn slice(&self, slice: Slice) -> Self {
        let indices = slice.indices(self.0.len());
        if indices.step == 1 && indices.len == self.0.len() {
            return self.clone();
        }
        Self(indices.positions().map(|i| self.0[i].clone()).collect())
    }

    /// Report whether an element is `value` or equals it, as Python's `in` does.
    ///
    /// # Errors
    /// Raises what an `__eq__` raises, and `RecursionError` when comparing
    /// containers that contain themselves.
    pub fn contains(&self, value: &Value) -> Result<bool> {
        for item in self.0.iter() {
            if compare::matches(item, value)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The position of the first element between `start` and `stop` that is
    /// `value` or equals it, as `tuple.index` returns it.
    ///
    /// # Errors
    /// Raises a value error if there is none, and as [`Self::contains`] does.
    pub fn index(
        &self,
        value: &Value,
        start: Option<&PyInt>,
        stop: Option<&PyInt>,
    ) -> Result<PyInt> {
        let span = slice::span(start, stop, self.0.len());
        for (index, item) in self.0.iter().enumerate().take(span.end).skip(span.start) {
            if compare::matches(item, value)? {
                return Ok(BigInt::from(index).into());
            }
        }
        Err(raise!(ValueError, "value is not in tuple"))
    }

    /// Count the elements that are `value` or equal it, as `tuple.count` does.
    ///
    /// # Errors
    /// Raises as [`Self::contains`] does.
    pub fn count(&self, value: &Value) -> Result<PyInt> {
        let mut count = 0;
        for item in self.0.iter() {
            count += i64::from(compare::matches(item, value)?);
        }
        Ok(PyInt::from(count))
    }

    /// Compare with another tuple, as Python's `==` does.
    ///
    /// # Errors
    /// Raises `RecursionError` when comparing tuples that contain themselves.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(&self.clone().into(), &other.clone().into())
    }

    /// Order this tuple against another, as Python's `<`, `<=`, `>` and `>=`
    /// do.
    ///
    /// # Errors
    /// Raises a type error for elements that do not support the operator,
    /// and `RecursionError` when comparing tuples that contain themselves.
    pub fn compare(&self, other: &Self, op: Order) -> Result<bool> {
        compare::order(&self.clone().into(), &other.clone().into(), op)
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    pub(crate) fn take_unique(&mut self, out: &mut Vec<Value>) {
        if let Some(values) = Rc::get_mut(&mut self.0) {
            value::take_containers(values, out);
        }
    }

    /// Unpack exactly `N` elements, as a tuple assignment target does.
    ///
    /// # Errors
    /// Raises a value error when the length differs from `N`.
    pub fn unpack<const N: usize>(&self) -> Result<[Value; N]> {
        value::unpack(&self.0, true)
    }

    /// Unpack `B` leading and `A` trailing elements, as an assignment target
    /// with a starred name does, and collect the elements between them in a
    /// list.
    ///
    /// # Errors
    /// Raises a value error when there are fewer than `B + A` elements.
    pub fn unpack_starred<const B: usize, const A: usize>(
        &self,
    ) -> Result<([Value; B], PyList, [Value; A])> {
        value::unpack_starred(self.0.to_vec())
    }

    pub(crate) fn values(&self) -> &[Value] {
        &self.0
    }

    /// Format the tuple as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    pub fn to_str(&self) -> Result<String> {
        Value::from(self.clone()).repr()
    }
}

impl Drop for PyTuple {
    fn drop(&mut self) {
        if Rc::strong_count(&self.0) != 1 {
            return;
        }
        let mut values = Vec::new();
        self.take_unique(&mut values);
        value::release(values);
    }
}

impl IntoIterator for PyTuple {
    type Item = Value;
    type IntoIter = TupleIter;

    fn into_iter(self) -> TupleIter {
        TupleIter {
            tuple: self,
            index: 0,
        }
    }
}

/// An iterator over a tuple's elements.
#[derive(Debug, Clone)]
pub struct TupleIter {
    tuple: PyTuple,
    index: usize,
}

impl Iterator for TupleIter {
    type Item = Value;

    fn next(&mut self) -> Option<Value> {
        let item = self.tuple.0.get(self.index).cloned()?;
        self.index += 1;
        Some(item)
    }
}

#[cfg(test)]
mod tests;
