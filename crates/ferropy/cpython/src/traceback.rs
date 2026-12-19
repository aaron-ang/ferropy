//! The traceback entries that native bodies add to the exceptions that
//! leave their operations, as `CPython`'s eval loop adds one for each frame
//! that an exception passes through.

use std::{cell::OnceCell, ptr};

use pyo3::{
    Bound, PyAny, PyErr, Python, ffi,
    types::{PyAnyMethods as _, PyTuple},
};

use crate::errors;
#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
use crate::layout;

/// Where an operation of a native body is in the function's code: the
/// instruction that runs it in `CPython` and its line, as a traceback
/// entry records them in `tb_lasti` and `tb_lineno`. A `lasti` of -1 names
/// no instruction, so a traceback shows the line without positions.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    /// The instruction's offset in bytes.
    pub lasti: i32,
    /// The instruction's line.
    pub line: i32,
}

/// `err` with a traceback entry for `site` of the function whose code is
/// `code`, whose globals are `globals` and whose closure is `closure`, in
/// `frame`, a frame object made on the first call and kept for later ones,
/// as `CPython` keeps one frame object for each run of a function.
///
/// The entry's frame has the function's code and globals, as the frame
/// that runs the source would, but no locals, no `f_back`, and the first
/// line as its `f_lineno`. Failing to add the entry leaves `err` as it was,
/// as `PyTraceBack_Here` does in `CPython`'s eval loop.
pub(crate) fn add<'py>(
    py: Python<'py>,
    err: PyErr,
    code: &Bound<'py, PyAny>,
    globals: &Bound<'py, PyAny>,
    closure: Option<&Bound<'py, PyTuple>>,
    frame: &OnceCell<Bound<'py, PyAny>>,
    site: Site,
) -> PyErr {
    // The entry goes on the exception, so `PyO3` must create it now if it
    // deferred that. `CPython` creates it as the operation fails, too.
    let err = errors::normalize(py, err);
    if frame.get().is_none() {
        let Some(created) = object(py, code, globals, closure) else {
            return err;
        };
        frame.get_or_init(|| created);
    }
    let Some(frame) = frame.get() else {
        unreachable!("the frame object was just made")
    };
    let value = err.value(py);
    let next = match err.traceback(py) {
        Some(next) => next.into_any(),
        None => py.None().into_bound(py),
    };
    // SAFETY: the type object lives as long as the interpreter.
    let class = unsafe {
        Bound::from_borrowed_ptr(py, (&raw mut ffi::PyTraceBack_Type).cast::<ffi::PyObject>())
    };
    if let Ok(entry) = class.call1((next, frame, site.lasti, site.line)) {
        // SAFETY: the GIL is held, `value` is an exception and `entry` a
        // traceback, which the call does not steal. It fails only for
        // objects of other types.
        unsafe { ffi::PyException_SetTraceback(value.as_ptr(), entry.as_ptr()) };
    }
    err
}

// A new frame object for the function whose code is `code`, whose globals
// are `globals` and whose closure is `closure`, or `None`, with no
// exception set, if Python cannot make one.
fn object<'py>(
    py: Python<'py>,
    code: &Bound<'py, PyAny>,
    globals: &Bound<'py, PyAny>,
    closure: Option<&Bound<'py, PyTuple>>,
) -> Option<Bound<'py, PyAny>> {
    // SAFETY: the GIL is held, `code` is a code object and `globals` a
    // dict. The call returns a new reference, or null with an exception
    // set.
    let created = unsafe {
        Bound::from_owned_ptr_or_opt(
            py,
            ffi::PyFrame_New(
                ffi::PyThreadState_Get(),
                code.as_ptr().cast(),
                globals.as_ptr(),
                ptr::null_mut(),
            )
            .cast(),
        )
    };
    let Some(created) = created else {
        // SAFETY: the GIL is held.
        unsafe { ffi::PyErr_Clear() };
        return None;
    };
    give_closure(&created, closure);
    Some(created)
}

// Give `frame` the cells of `closure`, the closure of the function it
// stands for, where 3.12 leaves them out.
fn give_closure(frame: &Bound<'_, PyAny>, closure: Option<&Bound<'_, PyTuple>>) {
    #[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
    if let Some(closure) = closure {
        layout::copy_free_vars(frame, closure);
    }
    #[cfg(not(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED))))]
    let _ = (frame, closure);
}
