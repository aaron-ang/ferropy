//! Evaluate `super()` without arguments in a native method.
//!
//! `super()` finds its class and instance in the calling frame, which a
//! native body does not have, so the emitter only evaluates it as the
//! object of an attribute that it then reads. `CPython` compiles that form
//! to `LOAD_DEREF __class__`, a load of the first argument and
//! `LOAD_SUPER_ATTR`, which calls the global `super` with the two. Native
//! bodies run from 3.12, which has the instruction.

use std::ffi::CStr;

use pyo3::{
    Bound, PyAny, PyErr, PyResult, PyTypeInfo as _,
    exceptions::PyRuntimeError,
    ffi,
    types::{PyAnyMethods as _, PySuper, PyType},
};

use crate::entry::Frame;

/// `super()` in `super().attr`, in a method of a class whose `__class__`
/// cell the closure holds first. `global` is the value of the global
/// `super`, and `first` the method's first argument. An error that reading
/// the cell raises gets site `deref`, and others get `call`.
///
/// # Errors
///
/// Returns the error that `CPython` raises: `NameError` if the cell is
/// empty, `RuntimeError` if it holds no class, and any error of the call.
pub fn without_args<'py>(
    frame: &Frame<'py>,
    global: &Bound<'py, PyAny>,
    first: &Bound<'py, PyAny>,
    deref: usize,
    call: usize,
) -> PyResult<Bound<'py, PyAny>> {
    let py = global.py();
    let class = frame.at(frame.free(0, "__class__"), deref)?;
    let result = if !global.is(PySuper::type_object(py)) {
        // Another `super` gets the call without arguments.
        global.call0()
    } else if class.is_instance_of::<PyType>() {
        PySuper::type_object(py).call1((class, first))
    } else {
        // The builtin `super` then reads the frame, as a call without
        // arguments does, and finds no class in the cell.
        Err(not_a_type(&class))
    };
    frame.at(result, call)
}

// The error of `super_init_without_args` for a `__class__` cell that holds
// `class`, which is no class.
fn not_a_type(class: &Bound<'_, PyAny>) -> PyErr {
    // SAFETY: a live object's type has a NUL-terminated `tp_name`.
    let name = unsafe { CStr::from_ptr((*ffi::Py_TYPE(class.as_ptr())).tp_name) };
    let name = name.to_string_lossy();
    PyRuntimeError::new_err(format!("super(): __class__ is not a type ({name})"))
}
