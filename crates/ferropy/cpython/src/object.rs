//! Operations on any objects, as the bytecode for the same construct runs
//! them, for code that has no faster arm to take.

use std::ptr;

use pyo3::{
    Bound, PyAny, PyErr, PyResult, Python,
    exceptions::PyTypeError,
    ffi, intern,
    types::{PyAnyMethods as _, PyInt, PyString, PyTuple, PyTypeMethods as _},
};

use crate::errors;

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

/// Look up `name` as a special method on `object`'s type, binding a
/// descriptor if it has `tp_descr_get`, as `CPython`'s `LOAD_SPECIAL` does.
fn special<'py>(
    object: &Bound<'py, PyAny>,
    name: &Bound<'py, PyString>,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let py = object.py();
    // SAFETY: attached to the interpreter and `object` is live.
    let ty = unsafe { ffi::Py_TYPE(object.as_ptr()) };
    // SAFETY: `ty` is a live type object whose `tp_mro` is a tuple of types.
    let mro = unsafe { (*ty).tp_mro };
    if mro.is_null() {
        return Ok(None);
    }
    // SAFETY: `mro` is a live `PyTupleObject`.
    let len = unsafe { ffi::PyTuple_Size(mro) };
    let mut attr = None;
    for index in 0..len {
        // SAFETY: `0 <= index < len` and `mro` is a tuple of `PyTypeObject`s.
        let base = unsafe { ffi::PyTuple_GetItem(mro, index).cast::<ffi::PyTypeObject>() };
        // SAFETY: `base` is a live `PyTypeObject`.
        let dict = unsafe { (*base).tp_dict };
        if dict.is_null() {
            continue;
        }
        // SAFETY: `dict` is a dict and `name` is a live `PyString`.
        let found = unsafe { ffi::PyDict_GetItemWithError(dict, name.as_ptr()) };
        if !found.is_null() {
            // SAFETY: `found` is a live borrowed reference from `dict`.
            attr = Some(unsafe { Bound::from_borrowed_ptr(py, found) });
            break;
        }
        if PyErr::occurred(py) {
            return Err(PyErr::fetch(py));
        }
    }
    let Some(attr) = attr else {
        return Ok(None);
    };
    // SAFETY: `attr` is a live reference, so its type is live.
    let descr_get = unsafe { (*ffi::Py_TYPE(attr.as_ptr())).tp_descr_get };
    match descr_get {
        Some(get) => {
            // SAFETY: attached to the interpreter and all pointers are live.
            unsafe {
                Bound::from_owned_ptr_or_err(py, get(attr.as_ptr(), object.as_ptr(), ty.cast()))
                    .map(Some)
            }
        }
        None => Ok(Some(attr)),
    }
}

/// Enter `manager` for a `with` statement: look up `__exit__` and `__enter__`
/// on its type, call `__enter__()`, and return `(exit, entered)`.
///
/// # Errors
///
/// Raises `TypeError` if `__exit__` or `__enter__` is missing on `manager`'s
/// type, or returns the error that looking up or calling `__enter__` raises.
pub fn enter<'py>(manager: &Bound<'py, PyAny>) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    let py = manager.py();
    let missing = |method: &str| {
        let name = manager
            .get_type()
            .name()
            .map_or_else(|_| String::from("object"), |name| name.to_string());
        errors::new::<PyTypeError>(
            py,
            &format!(
                "'{name}' object does not support the context manager protocol \
                 (missed {method} method)"
            ),
        )
    };
    let exit = special(manager, intern!(py, "__exit__"))?.ok_or_else(|| missing("__exit__"))?;
    let enter = special(manager, intern!(py, "__enter__"))?.ok_or_else(|| missing("__enter__"))?;
    let entered = enter.call0()?;
    Ok((exit, entered))
}

/// Leave a `with` statement normally by calling `exit(None, None, None)`.
///
/// # Errors
///
/// Returns the error that `exit` raises.
pub fn exit_normal(exit: &Bound<'_, PyAny>) -> PyResult<()> {
    let py = exit.py();
    exit.call1((py.None(), py.None(), py.None()))?;
    Ok(())
}

/// Leave a `with` statement with an active exception by calling
/// `exit(type, value, traceback)` and testing whether its result is truthy.
///
/// # Errors
///
/// Returns the error that calling `exit` or testing its result's truth raises.
pub fn exit_error(exit: &Bound<'_, PyAny>, err: &PyErr) -> PyResult<bool> {
    let py = exit.py();
    let result = exit.call1((err.get_type(py), err.value(py), err.traceback(py)))?;
    result.is_truthy()
}
