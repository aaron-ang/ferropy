//! Python tuples as immutable shared sequences.

use std::rc::Rc;

use num_bigint::BigInt;

use crate::{
    PyInt, Python, Result, RuntimeError, Value,
    value::{self, position, write_sequence},
};

/// A Python `tuple`. Its elements never change, so cloning it is not observable.
#[derive(Debug, Clone, PartialEq)]
pub struct PyTuple(Rc<[Value]>);

impl PyTuple {
    /// Create a tuple from its elements.
    #[must_use]
    pub fn new(values: Vec<Value>) -> Self {
        Self(values.into())
    }

    /// The number of elements, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        BigInt::from(self.0.len()).into()
    }

    /// Read an element, counting from the end for negative indices.
    ///
    /// # Errors
    /// Raises an index error outside the tuple.
    pub fn get(&self, index: &PyInt) -> Result<Value> {
        position(index, self.0.len())
            .map(|i| self.0[i].clone())
            .ok_or(RuntimeError::new("IndexError: tuple index out of range"))
    }

    /// Report whether an element equals `value`, as Python's `in` does.
    ///
    /// # Errors
    /// Never fails. The result type matches the other containers.
    pub fn contains(&self, value: &Value) -> Result<bool> {
        Ok(self.0.iter().any(|item| item == value))
    }

    /// Unpack exactly `N` elements, as a tuple assignment target does.
    ///
    /// # Errors
    /// Raises a value error when the length differs from `N`.
    pub fn unpack<const N: usize>(&self, python: Python) -> Result<[Value; N]> {
        value::unpack(&self.0, true, python)
    }

    pub(crate) fn values(&self) -> &[Value] {
        &self.0
    }

    /// Format the tuple as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    pub fn to_str(&self) -> Result<String> {
        let mut out = String::new();
        self.write_repr(&mut out, &mut Vec::new())?;
        Ok(out)
    }

    pub(crate) fn write_repr(&self, out: &mut String, active: &mut Vec<*const ()>) -> Result<()> {
        out.push('(');
        if write_sequence(out, active, self.0.iter())? == 1 {
            out.push(',');
        }
        out.push(')');
        Ok(())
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
