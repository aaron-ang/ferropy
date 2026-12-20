use std::ptr;

use pyo3::{
    Bound, PyAny, PyErr, Python, ffi,
    types::{PyAnyMethods as _, PyTraceback},
};

#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
use crate::layout;
use crate::{entry::Frame, errors};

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
    /// The index of the constant this site loads from `co_consts`, if any.
    pub constant: Option<usize>,
}

/// `err` with a traceback entry for `site` of the function that `frame`
/// runs for, in the frame object that `frame` makes on the first call and
/// keeps for later ones, as `CPython` keeps one frame object for each run
/// of a function.
///
/// The entry's frame has the function's code and globals, as the frame
/// that runs the source would, and its arguments, as the call bound them,
/// as its locals, but no other locals, no `f_back`, and the first line as
/// its `f_lineno`.
/// Failing to add the entry leaves `err` as it was, as `PyTraceBack_Here`
/// does in `CPython`'s eval loop.
pub(crate) fn add<'py>(py: Python<'py>, err: PyErr, frame: &Frame<'py>, site: Site) -> PyErr {
    // The entry goes on the exception, so `PyO3` must create it now if it
    // deferred that. `CPython` creates it as the operation fails, too.
    let err = errors::normalize(py, err);
    if frame.object.get().is_none() {
        let Some(created) = object(py, frame) else {
            return err;
        };
        frame.object.get_or_init(|| created);
    }
    let Some(object) = frame.object.get() else {
        unreachable!("the frame object was just made")
    };
    let next = match err.traceback(py) {
        Some(next) => next.into_any(),
        None => py.None().into_bound(py),
    };
    // SAFETY: the type object lives as long as the interpreter.
    let class = unsafe {
        Bound::from_borrowed_ptr(py, (&raw mut ffi::PyTraceBack_Type).cast::<ffi::PyObject>())
    };
    if let Ok(entry) = class.call1((next, object, site.lasti, site.line))
        && let Ok(entry) = entry.cast_into::<PyTraceback>()
    {
        err.set_traceback(py, Some(entry));
    }
    PyErr::from_value(err.into_value(py).into_bound(py).into_any())
}

// A new frame object for the function that `frame` runs for, holding its
// arguments, or `None`, with no exception set, if Python cannot make one.
fn object<'py>(py: Python<'py>, frame: &Frame<'py>) -> Option<Bound<'py, PyAny>> {
    // SAFETY: the GIL is held, the code is a code object and the globals a
    // dict. The call returns a new reference, or null with an exception
    // set.
    let created = unsafe {
        Bound::from_owned_ptr_or_opt(
            py,
            ffi::PyFrame_New(
                ffi::PyThreadState_Get(),
                frame.code.as_ptr().cast(),
                frame.globals.as_ptr(),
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
    fill(&created, frame);
    Some(created)
}

// PyFrame_New leaves argument slots empty. 3.11 copies its locals dict to
// slots; 3.12 requires direct writes; 3.13+ exposes a locals proxy.
fn fill(created: &Bound<'_, PyAny>, frame: &Frame<'_>) {
    #[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
    layout::fill_locals(created, &frame.arguments, frame.closure.as_ref());
    #[cfg(any(not(Py_3_12), Py_3_13))]
    {
        let py = created.py();
        let (Ok(locals), Ok(names)) = (
            created.getattr(pyo3::intern!(py, "f_locals")),
            frame.code.getattr(pyo3::intern!(py, "co_varnames")),
        ) else {
            return;
        };
        for (name, argument) in names.try_iter().into_iter().flatten().zip(&frame.arguments) {
            // A traceback without the argument is still the traceback, as
            // for a frame object that cannot be made.
            if let Ok(name) = name {
                let _ = locals.set_item(name, argument);
            }
        }
        #[cfg(not(Py_3_12))]
        // SAFETY: PyFrame_New just created this frame, and its locals dict
        // now holds the arguments that bind its first local slots.
        unsafe {
            ffi::PyFrame_LocalsToFast(created.as_ptr().cast(), 0);
        };
    }
}
