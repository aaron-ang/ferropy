//! Python lists as shared, mutable handles.

use std::{
    cell::{Ref, RefCell},
    iter::FusedIterator,
    mem,
    ops::Range,
    rc::Rc,
};

use num_bigint::BigInt;

use crate::{
    PyInt, Result, Slice, Source, Value,
    compare::{self, Order, Step},
    object::object_items,
    order, raise, repeat, slice,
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
            .ok_or_else(|| raise!(IndexError, "list index out of range"))
    }

    /// Replace an element, counting from the end for negative indices.
    ///
    /// # Errors
    /// Raises an index error outside the list.
    pub fn set(&self, index: &PyInt, value: Value) -> Result<()> {
        let mut values = self.0.borrow_mut();
        let i = position(index, values.len())
            .ok_or_else(|| raise!(IndexError, "list assignment index out of range"))?;
        // Dropping the old element can run code that uses the list.
        let old = mem::replace(&mut values[i], value);
        drop(values);
        drop(old);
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
        // CPython reads every item of an iterable before it computes the
        // indices, which an `__next__` can change.
        let values = match values {
            Value::Object(object) => object_items(&object)?.collect::<Result<Vec<_>>>()?,
            Value::Generator(generator) => generator.collect::<Result<Vec<_>>>()?,
            other => {
                let step = slice.indices(self.len()).step;
                other.elements().ok_or_else(|| {
                    if step == 1 {
                        raise!(TypeError, "can only assign an iterable")
                    } else {
                        raise!(TypeError, "must assign iterable to extended slice")
                    }
                })?
            }
        };
        let indices = slice.indices(self.len());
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
            return Err(raise!(
                ValueError,
                "attempt to assign sequence of size {} to extended slice of size {}",
                values.len(),
                indices.len
            ));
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

    /// Build a new list of this list's elements followed by `other`'s, as
    /// `a + b` does. Neither list changes.
    #[must_use]
    pub fn concat(&self, other: &Self) -> Self {
        let mut values = self.0.borrow().clone();
        values.extend(other.0.borrow().iter().cloned());
        Self::new(values)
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
        let mut items = self.0.borrow_mut();
        // An empty list keeps its storage, which `sort_with` tests.
        let removed = if values.is_empty() {
            items.drain(..).collect()
        } else {
            mem::replace(&mut *items, values)
        };
        drop(items);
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
        let i = position(index, values.len())
            .ok_or_else(|| raise!(IndexError, "list assignment index out of range"))?;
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
            values.extend(kept);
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

    /// Create a list from an iterable, as `list(iterable)` does. The list is
    /// a copy, even of a list argument.
    ///
    /// # Errors
    /// Raises the errors of iterating `source`.
    pub fn from_source(source: Source) -> Result<Self> {
        let values = source.start()?.collect::<Result<Vec<_>>>()?;
        Ok(Self::new(values))
    }

    /// Append the items of an iterable, as `xs.extend(values)` and
    /// `xs += values` do.
    ///
    /// # Errors
    /// Raises the errors of iterating `source`. The items before an error
    /// stay in the list.
    pub fn extend(&self, source: Source) -> Result<()> {
        match source {
            // A list is copied as it is when the call starts, so `xs.extend(xs)`
            // doubles it.
            Source::List(list) => {
                let values = list.snapshot();
                self.0.borrow_mut().extend(values);
            }
            Source::Tuple(tuple) => self.0.borrow_mut().extend(tuple.values().iter().cloned()),
            // Other items arrive one at a time, so `__next__` and a generator
            // see the list grow, and no borrow is held while an item is taken.
            other => {
                for item in other.start()? {
                    self.append(item?);
                }
            }
        }
        Ok(())
    }

    /// Remove every element, as `xs.clear()` does. The elements are released
    /// after the borrow ends, since their `__del__` can use the list.
    pub fn clear(&self) {
        // A list with storage keeps some, which `sort_with` sees as a change.
        let mut values = self.0.borrow_mut();
        let storage = usize::from(values.capacity() != 0);
        let removed = mem::replace(&mut *values, Vec::with_capacity(storage));
        drop(values);
        value::release(removed);
    }

    /// Reverse the elements in place, as `xs.reverse()` does.
    pub fn reverse(&self) {
        self.0.borrow_mut().reverse();
    }

    /// Insert an element before `index`, as `xs.insert(index, value)` does.
    /// A negative index counts from the end, and an index past either end
    /// clamps to it.
    ///
    /// # Errors
    /// Raises an overflow error for an index outside the index range.
    pub fn insert(&self, index: &PyInt, value: Value) -> Result<()> {
        let index = index.index()?;
        let mut values = self.0.borrow_mut();
        let len = values.len();
        let at = if index < 0 {
            len.saturating_sub(index.unsigned_abs())
        } else {
            index.unsigned_abs().min(len)
        };
        values.insert(at, value);
        Ok(())
    }

    /// Copy the elements into a new list, as `xs.copy()` does.
    #[must_use]
    pub fn copy(&self) -> Self {
        Self::new(self.snapshot())
    }

    /// Sort the list in place, as `list.sort` does. Equal elements keep
    /// their order, in reverse too.
    ///
    /// # Errors
    /// Raises a type error for elements that `<` does not order, which
    /// leaves the elements in an unspecified order.
    pub fn sort(&self, reverse: bool) -> Result<()> {
        self.sort_with(|values| order::sort(values, reverse))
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
        self.sort_with(|values| order::sort_by(values, reverse, key))
    }

    // Sort the elements out of the list, so that no borrow is held while an
    // `<` or a key runs Python code. The list is empty meanwhile, and a change
    // made to it then is discarded.
    fn sort_with(&self, sort: impl FnOnce(&mut [Value]) -> Result<()>) -> Result<()> {
        let mut values = mem::take(&mut *self.0.borrow_mut());
        let sorted = sort(&mut values);
        // CPython detects a change by the storage the list allocated since,
        // which no later change gives back.
        let added = self.0.replace(values);
        sorted?;
        if added.capacity() != 0 {
            return Err(raise!(ValueError, "list modified during sort"));
        }
        Ok(())
    }

    /// Remove and return the element at `index`, or the last element.
    ///
    /// # Errors
    /// Raises an index error for an empty list or an index outside the list,
    /// and an overflow error for an index outside the range of `isize`.
    pub fn pop(&self, index: Option<&PyInt>) -> Result<Value> {
        index.map(PyInt::index).transpose()?;
        let mut values = self.0.borrow_mut();
        if values.is_empty() {
            return Err(raise!(IndexError, "pop from empty list"));
        }
        let i = match index {
            None => values.len() - 1,
            Some(index) => position(index, values.len())
                .ok_or_else(|| raise!(IndexError, "pop index out of range"))?,
        };
        Ok(values.remove(i))
    }

    // Find the first element among `positions` that is `value` or equals it.
    // An `__eq__` can change the list.
    fn find(&self, value: &Value, mut positions: Range<usize>) -> Result<Option<usize>> {
        loop {
            let (index, undecided) = {
                let items = self.items();
                loop {
                    let Some(index) = positions.next() else {
                        return Ok(None);
                    };
                    let Some(item) = items.get(index) else {
                        return Ok(None);
                    };
                    match compare::step(item, value) {
                        Step::Equal(false) => {}
                        step => break (index, step),
                    }
                }
            };
            if compare::run(undecided)? {
                return Ok(Some(index));
            }
        }
    }

    /// Report whether an element is `value` or equals it, as Python's `in` does.
    ///
    /// # Errors
    /// Raises what an `__eq__` raises, and `RecursionError` when comparing
    /// containers that contain themselves.
    pub fn contains(&self, value: &Value) -> Result<bool> {
        Ok(self.find(value, 0..usize::MAX)?.is_some())
    }

    /// The position of the first element between `start` and `stop` that is
    /// `value` or equals it, as `list.index` returns it.
    ///
    /// # Errors
    /// Raises a value error if there is none, and as [`Self::contains`] does.
    pub fn index(
        &self,
        value: &Value,
        start: Option<&PyInt>,
        stop: Option<&PyInt>,
    ) -> Result<PyInt> {
        let positions = slice::span(start, stop, self.len());
        self.find(value, positions)?
            .map(|index| BigInt::from(index).into())
            .ok_or_else(|| raise!(ValueError, "value is not in list"))
    }

    /// Count the elements that are `value` or equal it, as `list.count` does.
    ///
    /// # Errors
    /// Raises as [`Self::contains`] does.
    pub fn count(&self, value: &Value) -> Result<PyInt> {
        let (mut count, mut next) = (0, 0);
        while let Some(index) = self.find(value, next..usize::MAX)? {
            count += 1;
            next = index + 1;
        }
        Ok(PyInt::from(count))
    }

    /// Remove the first element that is `value` or equals it, as
    /// `list.remove` does.
    ///
    /// # Errors
    /// Raises a value error if there is none, and as [`Self::contains`] does.
    pub fn remove(&self, value: &Value) -> Result<()> {
        let index = self
            .find(value, 0..usize::MAX)?
            .ok_or_else(|| raise!(ValueError, "value is not in list"))?;
        let mut values = self.0.borrow_mut();
        // The comparison can have made the list shorter.
        let removed = (index < values.len()).then(|| values.remove(index));
        drop(values);
        value::release(removed.into_iter().collect());
        Ok(())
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
    pub fn to_str(&self) -> Result<String> {
        Value::from(self.clone()).repr()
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
