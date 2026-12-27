//! Assignments to several targets, as `UNPACK_SEQUENCE` and `UNPACK_EX`
//! unpack their value.
//!
//! Both functions give the items in reverse, as the instructions push them.
//! When a store fails, variables that the array's items are bound to in order
//! then drop from the first target's item to the last's, as `CPython` pops
//! the items that are left.

use std::{array, ffi::CStr, mem};

use pyo3::{
    Bound, PyAny, PyResult,
    exceptions::{PyTypeError, PyValueError},
    ffi,
    types::{
        PyAnyMethods as _, PyIterator, PyList, PyListMethods as _, PyTuple, PyTupleMethods as _,
    },
};

use crate::errors;

/// The `N` items of `value`, last first, for targets without a star.
///
/// # Errors
///
/// Raises `TypeError` if `value` is not iterable and `ValueError` if it does
/// not have `N` items, and returns the error that iterating it raises.
#[inline]
pub fn sequence<'py, const N: usize>(
    value: &Bound<'py, PyAny>,
) -> PyResult<[Bound<'py, PyAny>; N]> {
    if let Ok(tuple) = value.cast_exact::<PyTuple>()
        && tuple.len() == N
    {
        // SAFETY: a tuple keeps its length, and each index is below it.
        return Ok(array::from_fn(|index| unsafe {
            tuple.get_item_unchecked(N - 1 - index)
        }));
    }
    #[cfg(not(Py_GIL_DISABLED))]
    if let Ok(list) = value.cast_exact::<PyList>()
        && list.len() == N
    {
        // SAFETY: each index is below the length, and with the GIL held no
        // other code changes the list between the reads.
        return Ok(array::from_fn(|index| unsafe {
            list.get_item_unchecked(N - 1 - index)
        }));
    }
    iterate(value)
}

/// The items of `value`, last first, for `N` targets of which the one at
/// `star` is starred and takes a new list of the items that the others leave.
///
/// # Errors
///
/// Raises `TypeError` if `value` is not iterable and `ValueError` if it has
/// fewer than `N - 1` items, and returns the error that iterating it raises.
pub fn starred<'py, const N: usize>(
    value: &Bound<'py, PyAny>,
    star: usize,
) -> PyResult<[Bound<'py, PyAny>; N]> {
    let py = value.py();
    let mut iterator = iterator(value)?;
    let mut items = Items::default();
    let too_few = |count: usize| {
        let least = N - 1;
        errors::new::<PyValueError>(
            py,
            &format!("not enough values to unpack (expected at least {least}, got {count})"),
        )
    };
    if !items.take(&mut iterator, star)? {
        return Err(too_few(items.0.len()));
    }
    // SAFETY: the GIL is held and the iterator is a live reference. The call
    // returns a new list, or null with an exception set.
    let rest = unsafe {
        Bound::from_owned_ptr_or_err(py, ffi::PySequence_List(iterator.as_ptr()))?
            .cast_into_unchecked::<PyList>()
    };
    items.0.push(rest.clone().into_any());
    let (len, after) = (rest.len(), N - 1 - star);
    let Some(end) = len.checked_sub(after) else {
        return Err(too_few(star + len));
    };
    for index in end..len {
        items.0.push(rest.get_item(index)?);
    }
    rest.del_slice(end, len)?;
    Ok(items.reversed())
}

#[cold]
fn iterate<'py, const N: usize>(value: &Bound<'py, PyAny>) -> PyResult<[Bound<'py, PyAny>; N]> {
    let py = value.py();
    let mut iterator = iterator(value)?;
    let mut items = Items::default();
    if !items.take(&mut iterator, N)? {
        let count = items.0.len();
        let message = format!("not enough values to unpack (expected {N}, got {count})");
        return Err(errors::new::<PyValueError>(py, &message));
    }
    if let Some(extra) = iterator.next() {
        drop(extra?);
        let message = format!("too many values to unpack (expected {N})");
        return Err(errors::new::<PyValueError>(py, &message));
    }
    Ok(items.reversed())
}

fn iterator<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyIterator>> {
    value.try_iter().map_err(|err| {
        let py = value.py();
        // SAFETY: the GIL is held, and `value` keeps its type and the type's
        // name alive.
        let (iterable, name) = unsafe {
            let class = ffi::Py_TYPE(value.as_ptr());
            (
                (*class).tp_iter.is_some() || ffi::PySequence_Check(value.as_ptr()) != 0,
                CStr::from_ptr((*class).tp_name),
            )
        };
        if iterable || !err.is_instance_of::<PyTypeError>(py) {
            return err;
        }
        let name = name.to_string_lossy();
        errors::new::<PyTypeError>(py, &format!("cannot unpack non-iterable {name} object"))
    })
}

// The items taken so far, dropped from the last to the first, as `CPython`
// pops them when unpacking fails.
#[derive(Default)]
struct Items<'py>(Vec<Bound<'py, PyAny>>);

impl<'py> Items<'py> {
    // Takes `count` items, or gives `false` if the iterator runs out first.
    fn take(&mut self, iterator: &mut Bound<'py, PyIterator>, count: usize) -> PyResult<bool> {
        for _ in 0..count {
            let Some(item) = iterator.next() else {
                return Ok(false);
            };
            self.0.push(item?);
        }
        Ok(true)
    }

    fn reversed<const N: usize>(mut self) -> [Bound<'py, PyAny>; N] {
        let mut items = mem::take(&mut self.0);
        items.reverse();
        items
            .try_into()
            .unwrap_or_else(|_| unreachable!("one item was taken for each target"))
    }
}

impl Drop for Items<'_> {
    fn drop(&mut self) {
        while self.0.pop().is_some() {}
    }
}
