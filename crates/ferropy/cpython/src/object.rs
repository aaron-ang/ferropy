//! Operations on any objects, as the bytecode for the same construct runs
//! them, for code that has no faster arm to take.

use std::ptr;

use pyo3::{
    Bound, PyAny, PyResult, Python, ffi,
    types::{PyAnyMethods as _, PyInt, PyString, PyTuple},
};

pub use crate::number::{
    inplace_add, inplace_and, inplace_floor_div, inplace_lshift, inplace_mul, inplace_or,
    inplace_pow, inplace_rem, inplace_rshift, inplace_sub, inplace_true_div, inplace_xor, pow,
};

/// A fresh list containing the objects in a compiled constant tuple.
///
/// # Errors
///
/// Returns the error that `PySequence_List` raises.
pub fn copy_list<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    // SAFETY: the pointer is a live reference and the GIL is held.
    unsafe { Bound::from_owned_ptr_or_err(value.py(), ffi::PySequence_List(value.as_ptr())) }
}

/// A fresh set containing the objects in a compiled constant frozenset.
///
/// # Errors
///
/// Returns the error that `PySet_New` raises.
pub fn copy_set<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    // SAFETY: the pointer is a live reference and the GIL is held.
    unsafe { Bound::from_owned_ptr_or_err(value.py(), ffi::PySet_New(value.as_ptr())) }
}

/// `x @ y`.
///
/// # Errors
///
/// Returns the error that `PyNumber_MatrixMultiply` raises.
pub fn matmul<'py>(x: &Bound<'py, PyAny>, y: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    // SAFETY: both pointers are live references and the GIL is held.
    unsafe {
        Bound::from_owned_ptr_or_err(x.py(), ffi::PyNumber_MatrixMultiply(x.as_ptr(), y.as_ptr()))
    }
}

/// `x @= y`.
///
/// # Errors
///
/// Returns the error that `PyNumber_InPlaceMatrixMultiply` raises.
pub fn inplace_matmul<'py>(
    x: &Bound<'py, PyAny>,
    y: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    // SAFETY: both pointers are live references and the GIL is held.
    unsafe {
        Bound::from_owned_ptr_or_err(
            x.py(),
            ffi::PyNumber_InPlaceMatrixMultiply(x.as_ptr(), y.as_ptr()),
        )
    }
}

/// `format(value, spec)`, as an f-string's replacement field formats its
/// value, with an empty spec when there is none.
///
/// # Errors
///
/// Returns the error that `PyObject_Format` raises.
pub fn format<'py>(
    value: &Bound<'py, PyAny>,
    spec: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let spec = spec.map_or(ptr::null_mut(), Bound::as_ptr);
    // SAFETY: the pointers are live references or null, which
    // `PyObject_Format` reads as an empty spec, and the GIL is held.
    unsafe { Bound::from_owned_ptr_or_err(value.py(), ffi::PyObject_Format(value.as_ptr(), spec)) }
}

/// The f-string made of `parts`, which are strings.
///
/// # Errors
///
/// Returns the error that joining the strings raises.
pub fn join<'py>(py: Python<'py>, parts: Vec<Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
    let parts = PyTuple::new(py, parts)?;
    let empty = PyString::new(py, "");
    // SAFETY: both pointers are live references and the GIL is held.
    unsafe { Bound::from_owned_ptr_or_err(py, ffi::PyUnicode_Join(empty.as_ptr(), parts.as_ptr())) }
}

/// `lower:upper:step`, with `None` for each part left out.
///
/// # Errors
///
/// Returns the error that creating the slice raises.
pub fn slice<'py>(
    py: Python<'py>,
    lower: Option<&Bound<'py, PyAny>>,
    upper: Option<&Bound<'py, PyAny>>,
    step: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let pointer = |part: Option<&Bound<'py, PyAny>>| part.map_or(ptr::null_mut(), Bound::as_ptr);
    // SAFETY: the pointers are live references or null, which
    // `PySlice_New` reads as `None`, and the GIL is held.
    unsafe {
        Bound::from_owned_ptr_or_err(
            py,
            ffi::PySlice_New(pointer(lower), pointer(upper), pointer(step)),
        )
    }
}

/// The `int` that `literal` spells in Python syntax, with any base prefix
/// and underscores, for a literal too large for an `i64`.
///
/// # Errors
///
/// Returns the error that parsing raises, which a literal never causes.
pub fn int<'py>(py: Python<'py>, literal: &str) -> PyResult<Bound<'py, PyAny>> {
    py.get_type::<PyInt>().call1((literal, 0))
}

/// `ascii(value)`, as an f-string's `!a` conversion runs it.
///
/// # Errors
///
/// Returns the error that `PyObject_ASCII` raises.
pub fn ascii<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    // SAFETY: the pointer is a live reference and the GIL is held.
    unsafe { Bound::from_owned_ptr_or_err(value.py(), ffi::PyObject_ASCII(value.as_ptr())) }
}
