//! Python lists as shared, mutable handles.

use std::{cell::RefCell, iter::FusedIterator, rc::Rc};

use num_bigint::BigInt;

use crate::{
    PyInt, Result, RuntimeError, Value,
    value::{position, write_once, write_sequence},
};

/// A Python `list`. Cloning the handle aliases the same list, as Python names do.
///
/// Methods never hold a borrow while generated code runs, so they cannot
/// conflict with each other.
#[derive(Debug, Clone, Default)]
pub struct PyList(Rc<RefCell<Vec<Value>>>);

impl PyList {
    /// Create a list from its elements.
    #[must_use]
    pub fn new(values: Vec<Value>) -> Self {
        Self(Rc::new(RefCell::new(values)))
    }

    /// The number of elements, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        BigInt::from(self.0.borrow().len()).into()
    }

    /// Read an element, counting from the end for negative indices.
    ///
    /// # Errors
    /// Raises an index error outside the list.
    pub fn get(&self, index: &PyInt) -> Result<Value> {
        let values = self.0.borrow();
        position(index, values.len())
            .map(|i| values[i].clone())
            .ok_or(RuntimeError::new("IndexError: list index out of range"))
    }

    /// Replace an element, counting from the end for negative indices.
    ///
    /// # Errors
    /// Raises an index error outside the list.
    pub fn set(&self, index: &PyInt, value: Value) -> Result<()> {
        let mut values = self.0.borrow_mut();
        let i = position(index, values.len()).ok_or(RuntimeError::new(
            "IndexError: list assignment index out of range",
        ))?;
        values[i] = value;
        Ok(())
    }

    /// Append an element.
    pub fn append(&self, value: Value) {
        self.0.borrow_mut().push(value);
    }

    /// Remove and return the element at `index`, or the last element.
    ///
    /// # Errors
    /// Raises an index error for an empty list or an index outside the list.
    pub fn pop(&self, index: Option<&PyInt>) -> Result<Value> {
        let mut values = self.0.borrow_mut();
        if values.is_empty() {
            return Err(RuntimeError::new("IndexError: pop from empty list"));
        }
        let i = match index {
            None => values.len() - 1,
            Some(index) => position(index, values.len())
                .ok_or(RuntimeError::new("IndexError: pop index out of range"))?,
        };
        Ok(values.remove(i))
    }

    /// Report whether an element equals `value`, as Python's `in` does.
    ///
    /// # Errors
    /// Never fails. The result type matches the other containers.
    pub fn contains(&self, value: &Value) -> Result<bool> {
        Ok(self.0.borrow().iter().any(|item| item == value))
    }

    pub(crate) fn snapshot(&self) -> Vec<Value> {
        self.0.borrow().clone()
    }

    /// Format the list as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    pub fn to_str(&self) -> Result<String> {
        let mut out = String::new();
        self.write_repr(&mut out, &mut Vec::new())?;
        Ok(out)
    }

    pub(crate) fn write_repr(&self, out: &mut String, active: &mut Vec<*const ()>) -> Result<()> {
        write_once(
            out,
            active,
            Rc::as_ptr(&self.0).cast(),
            "[...]",
            |out, active| {
                out.push('[');
                write_sequence(out, active, self.0.borrow().iter())?;
                out.push(']');
                Ok(())
            },
        )
    }
}

impl PartialEq for PyList {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0.borrow() == *other.0.borrow()
    }
}

impl IntoIterator for PyList {
    type Item = Value;
    type IntoIter = ListIter;

    fn into_iter(self) -> ListIter {
        ListIter {
            list: Some(self),
            index: 0,
        }
    }
}

/// An iterator over a list that rereads its length on every step, so the
/// loop body observes its own mutations, as `CPython`'s list iterator does.
/// Once exhausted, it stays exhausted.
#[derive(Debug, Clone)]
pub struct ListIter {
    list: Option<PyList>,
    index: usize,
}

impl Iterator for ListIter {
    type Item = Value;

    fn next(&mut self) -> Option<Value> {
        let item = self.list.as_ref()?.0.borrow().get(self.index).cloned();
        if item.is_some() {
            self.index += 1;
        } else {
            self.list = None;
        }
        item
    }
}

impl FusedIterator for ListIter {}
