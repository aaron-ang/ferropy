use std::ffi::c_int;

#[cfg(all(windows, not(Py_3_14)))]
use pyo3::exceptions::PyRecursionError;
use pyo3::{PyErr, PyResult, Python, ffi};

#[cfg(all(windows, not(Py_3_14)))]
mod stack;

pub(crate) struct PythonCall<'py> {
    state: *mut State,
    _py: Python<'py>,
}

impl<'py> PythonCall<'py> {
    pub(crate) fn enter(py: Python<'py>) -> PyResult<Self> {
        #[cfg(all(windows, not(Py_3_14)))]
        if stack::exhausted() {
            return Err(PyRecursionError::new_err(
                "maximum recursion depth exceeded",
            ));
        }
        // SAFETY: the GIL is held, and this thread owns its recursion fields.
        unsafe {
            let state = ffi::PyThreadState_Get().cast::<State>();
            let previous = (*state).remaining;
            (*state).remaining -= 1;
            if previous <= 0 {
                // CPython's _Py_CheckRecursiveCallPy reserves 50 recovery calls.
                if (*state).headroom != 0 && (*state).remaining < -50 {
                    ffi::Py_FatalError(c"Cannot recover from Python stack overflow.".as_ptr());
                }
                if (*state).headroom == 0 {
                    (*state).headroom += 1;
                    ffi::PyErr_SetString(
                        ffi::PyExc_RecursionError,
                        c"maximum recursion depth exceeded".as_ptr(),
                    );
                    (*state).headroom -= 1;
                    (*state).remaining += 1;
                    return Err(PyErr::fetch(py));
                }
            }
            Ok(Self { state, _py: py })
        }
    }
}

impl Drop for PythonCall<'_> {
    fn drop(&mut self) {
        // SAFETY: the Python token keeps this guard within its attached call.
        unsafe { (*self.state).remaining += 1 };
    }
}

// PyThreadState through recursion_headroom, from cpython/pystate.h.
#[repr(C)]
struct State {
    prev: *mut ffi::PyThreadState,
    next: *mut ffi::PyThreadState,
    interpreter: *mut ffi::PyInterpreterState,
    #[cfg(Py_3_13)]
    eval_breaker: usize,
    status: u32,
    #[cfg(Py_3_14)]
    holds_gil: c_int,
    #[cfg(Py_3_15)]
    gil_requested: c_int,
    #[cfg(Py_3_13)]
    whence: c_int,
    #[cfg(Py_3_13)]
    attachment: c_int,
    remaining: c_int,
    limit: c_int,
    #[cfg(not(Py_3_14))]
    c_remaining: c_int,
    headroom: c_int,
}
