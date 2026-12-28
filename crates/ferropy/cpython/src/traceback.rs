use std::{cell::Cell, ptr};

#[cfg(not(Py_GIL_DISABLED))]
use pyo3::types::{PyTuple, PyTupleMethods};
use pyo3::{
    Bound, PyAny, PyErr, Python, ffi,
    types::{PyAnyMethods as _, PyString, PyTraceback},
};

#[cfg(not(Py_GIL_DISABLED))]
use crate::layout;
use crate::{
    entry::{Frame, Object},
    errors,
};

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
    /// The index of what this site loads, if it loads a constant from
    /// `co_consts` or a free variable that `co_freevars` names.
    pub index: Option<usize>,
}

/// `err` with a traceback entry for `site` of the function that `frame`
/// runs for, in the frame object that `frame` makes on the first call and
/// keeps for later ones, as `CPython` keeps one frame object for each run
/// of a function. `called` says whether an operation of the function raised
/// `err`, rather than the function itself.
///
/// The entry's frame is at `site`, was called by the running Python
/// function, and holds the arguments until [`Frame::save`] stores the
/// function's variables.
/// Failing to add the entry leaves `err` as it was, as `PyTraceBack_Here`
/// does in `CPython`'s eval loop.
pub(crate) fn add<'py>(
    py: Python<'py>,
    err: PyErr,
    frame: &Frame<'py>,
    site: Site,
    called: bool,
) -> PyErr {
    // The entry goes on the exception, so `PyO3` must create it now if it
    // deferred that. `CPython` creates it as the operation fails, too.
    let err = errors::normalize(py, err);
    if frame.object.get().is_none() {
        let Some(created) = object(py, frame) else {
            return err;
        };
        frame.object.get_or_init(|| created);
    }
    let Some(Object { frame: object, .. }) = frame.object.get() else {
        unreachable!("the frame object was just made")
    };
    move_to(object, site);
    let next = match err.traceback(py) {
        Some(next) => {
            if called {
                adopt(object, &next);
            }
            next.into_any()
        }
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
// arguments and closure, or `None`, with no exception set, if Python cannot
// make one.
fn object<'py>(py: Python<'py>, frame: &Frame<'py>) -> Option<Object<'py>> {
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
    #[cfg(not(Py_GIL_DISABLED))]
    let names = variables(frame);
    #[cfg(not(Py_GIL_DISABLED))]
    {
        // The parameters are the code's first variables.
        for (index, argument) in frame.arguments.iter().enumerate() {
            layout::bind_local(&created, index, Some(argument.clone()));
        }
        if let Some(names) = &names {
            bind_closure(&created, frame, names.len());
        }
        // SAFETY: the GIL is held. The call returns a borrowed reference to
        // the running Python function's frame object, or null.
        let caller = unsafe { Bound::from_borrowed_ptr_or_opt(py, ffi::PyEval_GetFrame().cast()) };
        if let Some(caller) = caller {
            layout::set_back(&created, &caller);
        }
    }
    Some(Object {
        frame: created,
        bound: Cell::new(true),
        #[cfg(not(Py_GIL_DISABLED))]
        names,
    })
}

// The names of the variables of the function that `frame` runs for, but
// for its free variables, in the order of its frame's slots.
#[cfg(not(Py_GIL_DISABLED))]
fn variables<'py>(frame: &Frame<'py>) -> Option<Bound<'py, PyTuple>> {
    let names = pyo3::intern!(frame.code.py(), "co_varnames");
    frame.code.getattr(names).ok()?.cast_into().ok()
}

// Bind the free variables of `object`, which come after `first` others.
#[cfg(not(Py_GIL_DISABLED))]
fn bind_closure(object: &Bound<'_, PyAny>, frame: &Frame<'_>, first: usize) {
    for (index, cell) in frame.closure.iter().flatten().enumerate() {
        layout::bind_local(object, first + index, Some(cell));
    }
}

/// Store the values that `locals` names, or their absence, in the frame
/// object of the function that `frame` runs for, if it has one.
pub(crate) fn save<'py, const N: usize>(
    frame: &Frame<'py>,
    locals: [(&Bound<'py, PyString>, Option<Bound<'py, PyAny>>); N],
) {
    #[cfg(not(Py_GIL_DISABLED))]
    if let Some(Object {
        frame: object,
        bound,
        names: Some(names),
    }) = frame.object.get()
    {
        bound.set(true);
        // `CPython` refuses to clear the frame of a running function. This
        // one looks as though it had returned, so `frame.clear()` empties it.
        let closure = frame.closure.as_ref().map_or(0, PyTupleMethods::len);
        if layout::reopen(object, names.len() + closure) {
            bind_closure(object, frame, names.len());
        }
        for (name, value) in locals {
            // Both names are interned.
            if let Some(index) = names.iter_borrowed().position(|other| other.is(name)) {
                layout::bind_local(object, index, value);
            }
        }
    }
    #[cfg(Py_GIL_DISABLED)]
    let _ = (frame, locals);
}

/// Unbind the variables in the frame object of the function that `frame`
/// runs for, but for its free variables, if it has one.
#[cold]
pub(crate) fn release(frame: &Frame<'_>) {
    #[cfg(not(Py_GIL_DISABLED))]
    if let Some(Object {
        frame: object,
        bound,
        names: Some(names),
    }) = frame.object.get()
    {
        bound.set(false);
        for index in 0..names.len() {
            layout::bind_local(object, index, None);
        }
    }
    #[cfg(Py_GIL_DISABLED)]
    let _ = frame;
}

// Free-threaded builds run every function from source.
fn move_to(object: &Bound<'_, PyAny>, site: Site) {
    #[cfg(not(Py_GIL_DISABLED))]
    if site.lasti >= 0
        && let Ok(current) = object
            .getattr(pyo3::intern!(object.py(), "f_lasti"))
            .and_then(|lasti| lasti.extract())
    {
        layout::set_lasti(object, current, site.lasti);
    }
    #[cfg(Py_GIL_DISABLED)]
    let _ = (object, site);
}

// Make `object` the caller of the function whose frame `next` holds. That
// function returned to native code, which `CPython` does not see, so its
// frame names the native function's own caller.
fn adopt(object: &Bound<'_, PyAny>, next: &Bound<'_, PyTraceback>) {
    #[cfg(not(Py_GIL_DISABLED))]
    if let Ok(callee) = next.getattr(pyo3::intern!(next.py(), "tb_frame"))
        && !callee.is(object)
        && layout::back(&callee) == layout::back(object)
    {
        layout::set_back(&callee, object);
    }
    #[cfg(Py_GIL_DISABLED)]
    let _ = (object, next);
}
