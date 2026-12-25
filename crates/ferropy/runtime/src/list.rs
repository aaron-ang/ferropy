//! Python lists as shared, mutable handles.

use std::{
    cell::{Ref, RefCell},
    iter::FusedIterator,
    mem,
    rc::Rc,
};

use num_bigint::BigInt;

use crate::{
    PyInt, Python, Result, RuntimeError, Slice, Value,
    compare::{self, Order},
    order, repeat,
    value::{self, position},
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

    /// Copy the elements a slice selects into a new list.
    #[must_use]
    pub fn slice(&self, slice: Slice) -> Self {
        let values = self.0.borrow();
        let indices = slice.indices(values.len());
        Self::new(indices.positions().map(|i| values[i].clone()).collect())
    }

    /// Replace the elements a slice selects with the elements of an
    /// iterable, as `xs[i:j] = values` does. A slice with step 1 can change
    /// the list's length; any other slice must select as many elements as
    /// `values` has.
    ///
    /// # Errors
    /// Raises a value error when an extended slice and `values` differ in
    /// length, and a type error when `values` is not iterable.
    pub fn assign_slice(&self, slice: Slice, values: Value) -> Result<()> {
        let indices = slice.indices(self.len());
        let values = values
            .elements()
            .ok_or(RuntimeError::new(if indices.step == 1 {
                "TypeError: can only assign an iterable"
            } else {
                "TypeError: must assign iterable to extended slice"
            }))?;
        let mut items = self.0.borrow_mut();
        let removed: Vec<Value> = if indices.step == 1 {
            let start = indices.first.unsigned_abs();
            items.splice(start..start + indices.len, values).collect()
        } else if values.len() == indices.len {
            indices
                .positions()
                .zip(values)
                .map(|(i, value)| mem::replace(&mut items[i], value))
                .collect()
        } else {
            return Err(RuntimeError::owned(format!(
                "ValueError: attempt to assign sequence of size {} to extended slice of size {}",
                values.len(),
                indices.len
            )));
        };
        drop(items);
        value::release(removed);
        Ok(())
    }

    /// Build a new list that repeats this one `count` times, as `xs * n` does.
    ///
    /// # Errors
    /// Raises an overflow error for a count outside the index range and a
    /// memory error for a result that does not fit in memory.
    pub fn repeat(&self, count: &PyInt) -> Result<Self> {
        let count = repeat::count(count)?;
        let values = repeat::repeat(&self.items(), count)?;
        Ok(Self::new(values))
    }

    /// Repeat this list `count` times in place, as `xs *= n` does.
    ///
    /// # Errors
    /// Raises an overflow error for a count outside the index range and a
    /// memory error for a result that does not fit in memory.
    pub fn repeat_in_place(&self, count: &PyInt) -> Result<()> {
        let count = repeat::count(count)?;
        if count == 1 {
            return Ok(());
        }
        let values = repeat::repeat(&self.items(), count)?;
        let removed = mem::replace(&mut *self.0.borrow_mut(), values);
        value::release(removed);
        Ok(())
    }

    /// Remove an element, counting from the end for negative indices, as
    /// `del xs[i]` does.
    ///
    /// # Errors
    /// Raises an index error outside the list.
    pub fn delete(&self, index: &PyInt) -> Result<()> {
        let mut values = self.0.borrow_mut();
        let i = position(index, values.len()).ok_or(RuntimeError::new(
            "IndexError: list assignment index out of range",
        ))?;
        let removed = values.remove(i);
        drop(values);
        value::release(vec![removed]);
        Ok(())
    }

    /// Remove the elements a slice selects, as `del xs[i:j]` does.
    pub fn delete_slice(&self, slice: Slice) {
        let mut values = self.0.borrow_mut();
        let indices = slice.indices(values.len());
        let removed: Vec<Value> = if indices.step == 1 {
            let start = indices.first.unsigned_abs();
            values.drain(start..start + indices.len).collect()
        } else {
            let mut selected = vec![false; values.len()];
            for i in indices.positions() {
                selected[i] = true;
            }
            let mut kept = Vec::with_capacity(values.len() - indices.len);
            let mut removed = Vec::with_capacity(indices.len);
            for (value, selected) in values.drain(..).zip(selected) {
                if selected {
                    removed.push(value);
                } else {
                    kept.push(value);
                }
            }
            *values = kept;
            removed
        };
        drop(values);
        value::release(removed);
    }

    /// Append an element.
    #[inline]
    pub fn append(&self, value: Value) {
        self.0.borrow_mut().push(value);
    }

    /// Append the elements of an iterable, as `xs += values` does.
    ///
    /// # Errors
    /// Raises a type error when `values` is not iterable.
    pub fn extend(&self, values: Value) -> Result<()> {
        let type_name = values.type_name();
        let values = values.elements().ok_or_else(|| {
            RuntimeError::owned(format!("TypeError: '{type_name}' object is not iterable"))
        })?;
        self.0.borrow_mut().extend(values);
        Ok(())
    }

    /// Sort the list in place, as `list.sort` does. Equal elements keep
    /// their order, in reverse too.
    ///
    /// # Errors
    /// Raises a type error for elements that `<` does not order, which
    /// leaves the elements in an unspecified order.
    pub fn sort(&self, reverse: bool) -> Result<()> {
        order::sort(&mut self.0.borrow_mut(), reverse)
    }

    /// Sort the list in place by the keys of its elements, as `list.sort`
    /// with `key` does. The list is empty while the keys are computed, and
    /// any change made to it then is discarded.
    ///
    /// # Errors
    /// Raises what `key` raises, which leaves the list as it was, a type
    /// error for keys that `<` does not order, and a value error when `key`
    /// changed the list.
    pub fn sort_by(&self, reverse: bool, key: impl FnMut(&Value) -> Result<Value>) -> Result<()> {
        let mut values = mem::take(&mut *self.0.borrow_mut());
        let sorted = order::sort_by(&mut values, reverse, key);
        // CPython detects a change by the storage the list allocated since.
        let changed = mem::replace(&mut *self.0.borrow_mut(), values).capacity() != 0;
        sorted?;
        if changed {
            return Err(RuntimeError::new("ValueError: list modified during sort"));
        }
        Ok(())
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

    /// Report whether an element is `value` or equals it, as Python's `in` does.
    ///
    /// # Errors
    /// Raises `RecursionError` when comparing containers that contain themselves.
    pub fn contains(&self, value: &Value) -> Result<bool> {
        for item in self.items().iter() {
            if compare::matches(item, value)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Compare with another list, as Python's `==` does.
    ///
    /// # Errors
    /// Raises `RecursionError` when comparing lists that contain themselves.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(&self.clone().into(), &other.clone().into())
    }

    /// Order this list against another, as Python's `<`, `<=`, `>` and `>=`
    /// do.
    ///
    /// # Errors
    /// Raises a type error for elements that do not support the operator,
    /// and `RecursionError` when comparing lists that contain themselves.
    pub fn compare(&self, other: &Self, op: Order) -> Result<bool> {
        compare::order(&self.clone().into(), &other.clone().into(), op)
    }

    /// Iterate over the list, reading each element in place with `read`.
    /// `read` sees each element only while it runs, so the loop body can
    /// still change the list.
    ///
    /// # Panics
    /// Panics if `read` borrows the list mutably.
    #[must_use]
    pub fn iter_with<T, F: FnMut(&Value) -> T>(self, read: F) -> ListIter<F> {
        ListIter {
            list: Some(self),
            index: 0,
            read,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.0.borrow().len()
    }

    pub(crate) fn items(&self) -> Ref<'_, Vec<Value>> {
        self.0.borrow()
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    pub(crate) fn take_unique(&mut self, out: &mut Vec<Value>) {
        if let Some(values) = Rc::get_mut(&mut self.0) {
            value::take_containers(values.get_mut(), out);
        }
    }

    pub(crate) fn snapshot(&self) -> Vec<Value> {
        self.0.borrow().clone()
    }

    /// Format the list as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    /// Raises a recursion error when container nesting exceeds the repr limit.
    pub fn to_str(&self, python: Python) -> Result<String> {
        Value::from(self.clone()).repr(python)
    }
}

impl Drop for PyList {
    fn drop(&mut self) {
        if Rc::strong_count(&self.0) != 1 {
            return;
        }
        let mut values = Vec::new();
        self.take_unique(&mut values);
        value::release(values);
    }
}

impl IntoIterator for PyList {
    type Item = Value;
    type IntoIter = ListIter;

    fn into_iter(self) -> ListIter {
        self.iter_with(Value::clone)
    }
}

/// An iterator over a list that rereads its length on every step, so the
/// loop body observes its own mutations, as `CPython`'s list iterator does.
/// Once exhausted, it stays exhausted.
#[derive(Debug, Clone)]
pub struct ListIter<F = fn(&Value) -> Value> {
    list: Option<PyList>,
    index: usize,
    read: F,
}

impl<T, F: FnMut(&Value) -> T> Iterator for ListIter<F> {
    type Item = T;

    #[inline]
    fn next(&mut self) -> Option<T> {
        let item = self
            .list
            .as_ref()?
            .0
            .borrow()
            .get(self.index)
            .map(&mut self.read);
        if item.is_some() {
            self.index += 1;
        } else {
            self.list = None;
        }
        item
    }
}

impl<T, F: FnMut(&Value) -> T> FusedIterator for ListIter<F> {}
