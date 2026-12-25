//! Python dicts as shared, insertion-ordered handles.

use std::{
    cell::{Ref, RefCell},
    rc::Rc,
};

use foldhash::fast::RandomState;
use indexmap::IndexMap;
use num_bigint::BigInt;

use crate::{PyInt, PyTuple, Python, Result, RuntimeError, Value, compare, key::Key, repr, value};

/// Which part of each entry a dict iterator yields.
#[derive(Debug, Clone, Copy)]
pub enum View {
    /// Keys, as `dict.keys()` and plain iteration yield.
    Keys,
    /// Values, as `dict.values()` yields.
    Values,
    /// `(key, value)` tuples, as `dict.items()` yields.
    Items,
}

/// A Python `dict`. Cloning the handle aliases the same dict, as Python names do.
// Iteration follows insertion order, so the hasher is not observable.
// foldhash costs a fraction of SipHash. Strings, the keys that come from
// input, hash with SipHash first, so floods need SipHash collisions.
#[derive(Debug, Clone)]
pub struct PyDict(Rc<Table>);

#[derive(Debug)]
struct Table {
    // The release whose wording key errors use.
    python: Python,
    entries: RefCell<IndexMap<Key, Value, RandomState>>,
}

impl PyDict {
    /// Create an empty dict that raises the errors of `python`.
    #[must_use]
    pub fn new(python: Python) -> Self {
        Self(Rc::new(Table {
            python,
            entries: RefCell::default(),
        }))
    }

    /// Create a dict from entries in order. A later equal key replaces the
    /// value and keeps the first key, as a dict display does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn from_pairs(pairs: Vec<(Value, Value)>, python: Python) -> Result<Self> {
        let dict = Self::new(python);
        for (key, value) in pairs {
            dict.set(key, value)?;
        }
        Ok(dict)
    }

    /// The number of entries, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        BigInt::from(self.len()).into()
    }

    /// Look up `key`, as `dict[key]` does.
    ///
    /// # Errors
    /// Raises a key error for a missing key and a type error for an unhashable key.
    pub fn get(&self, key: Value) -> Result<Value> {
        let key = self.key(key)?;
        if let Some(value) = self.entries().get(&key) {
            return Ok(value.clone());
        }
        Err(self.missing(&key))
    }

    /// Look up `key`, returning `default` when it is missing, as `dict.get` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn get_or(&self, key: Value, default: Value) -> Result<Value> {
        let key = self.key(key)?;
        Ok(self.entries().get(&key).cloned().unwrap_or(default))
    }

    /// Insert or replace an entry, keeping the original key and position.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn set(&self, key: Value, value: Value) -> Result<()> {
        let key = self.key(key)?;
        self.0.entries.borrow_mut().insert(key, value);
        Ok(())
    }

    /// Remove an entry, as `del d[key]` does. The other entries keep their order.
    ///
    /// # Errors
    /// Raises a key error for a missing key and a type error for an unhashable key.
    pub fn delete(&self, key: Value) -> Result<()> {
        let key = self.key(key)?;
        let removed = self.0.entries.borrow_mut().shift_remove_entry(&key);
        match removed {
            Some((key, value)) => {
                value::release(vec![key.0, value]);
                Ok(())
            }
            None => Err(self.missing(&key)),
        }
    }

    /// Report whether `key` is present, as Python's `in` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn contains(&self, key: &Value) -> Result<bool> {
        let key = self.key(key.clone())?;
        Ok(self.entries().contains_key(&key))
    }

    /// Iterate over one view of the entries in insertion order.
    #[must_use]
    pub fn view(&self, view: View) -> DictIter {
        DictIter {
            dict: self.clone(),
            view,
            index: 0,
            len: self.len(),
        }
    }

    /// Format the dict as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    /// Raises a recursion error when container nesting exceeds the repr limit.
    pub fn to_str(&self, python: Python) -> Result<String> {
        Value::from(self.clone()).repr(python)
    }

    /// Compare with another dict, as Python's `==` does.
    ///
    /// # Errors
    /// Raises `RecursionError` when comparing dicts that contain themselves.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(&self.clone().into(), &other.clone().into())
    }

    // A failed key repr must not mask the original missing-key exception.
    fn missing(&self, key: &Key) -> RuntimeError {
        let text = repr::render(&key.0, self.0.python)
            .unwrap_or_else(|_| "<exception str() failed>".into());
        RuntimeError::owned(format!("KeyError: {text}"))
    }

    fn key(&self, value: Value) -> Result<Key> {
        Key::stored(value, "a dict key", self.0.python)
    }

    fn entries(&self) -> Ref<'_, IndexMap<Key, Value, RandomState>> {
        self.0.entries.borrow()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries().len()
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    pub(crate) fn take_unique(&mut self, out: &mut Vec<Value>) {
        if let Some(entries) = Rc::get_mut(&mut self.0) {
            for (key, mut value) in entries.entries.get_mut().drain(..) {
                let mut key = key.0;
                value::take_containers([&mut key, &mut value], out);
            }
        }
    }

    pub(crate) fn with_entry<R>(
        &self,
        other: &Self,
        index: usize,
        f: impl FnOnce(&Value, Option<&Value>) -> R,
    ) -> Option<R> {
        let entries = self.entries();
        let (key, value) = entries.get_index(index)?;
        Some(f(value, other.entries().get(key)))
    }

    // Visit alternating keys and values in insertion order, borrowing only
    // until the formatting step has copied a handle or written a scalar.
    pub(crate) fn with_item<R>(&self, index: usize, f: impl FnOnce(&Value) -> R) -> R {
        let entries = self.entries();
        let (key, value) = entries.get_index(index / 2).expect("index within dict");
        f(if index.is_multiple_of(2) {
            &key.0
        } else {
            value
        })
    }

    pub(crate) fn pairs(&self) -> Vec<(Value, Value)> {
        self.entries()
            .iter()
            .map(|(key, value)| (key.0.clone(), value.clone()))
            .collect()
    }

    pub(crate) fn keys(&self) -> Vec<Value> {
        self.entries().keys().map(|key| key.0.clone()).collect()
    }
}

impl Drop for PyDict {
    fn drop(&mut self) {
        if Rc::strong_count(&self.0) != 1 {
            return;
        }
        let mut values = Vec::new();
        self.take_unique(&mut values);
        value::release(values);
    }
}

/// An iterator over a dict view that detects size changes, as `CPython` does.
///
/// # Errors
/// Yields a runtime error when the dict changed size since iteration began.
#[derive(Debug)]
pub struct DictIter {
    dict: PyDict,
    view: View,
    index: usize,
    len: usize,
}

impl Iterator for DictIter {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let entries = self.dict.entries();
        if entries.len() != self.len {
            return Some(Err(RuntimeError::new(
                "RuntimeError: dictionary changed size during iteration",
            )));
        }
        let (key, value) = entries.get_index(self.index)?;
        self.index += 1;
        Some(Ok(match self.view {
            View::Keys => key.0.clone(),
            View::Values => value.clone(),
            View::Items => Value::Tuple(PyTuple::new(vec![key.0.clone(), value.clone()])),
        }))
    }
}

#[cfg(test)]
mod tests;
