//! What native loops do where the eval loop checks its eval breaker, at
//! each backward jump.

use pyo3::{PyResult, Python};
#[cfg(Py_GIL_DISABLED)]
use pyo3::{exceptions::PyRuntimeError, ffi};

#[cfg(Py_3_12)]
use crate::layout;

/// Honor pending interpreter work and let waiting threads run at a backward
/// jump. Python 3.12 and later check the eval breaker first; 3.11 releases
/// the GIL every time. Pending signal handlers run as in a Python loop.
/// Free-threaded builds acknowledge stop-the-world requests through detach
/// and reattach on patched interpreter releases. Other pending interpreter
/// events are not dispatched here.
///
/// # Errors
///
/// Returns the error that a signal handler raises, such as
/// `KeyboardInterrupt`, or a runtime error on a free-threaded interpreter
/// without reliable stop-the-world handling during detach.
#[inline]
pub fn back_edge(py: Python<'_>) -> PyResult<()> {
    #[cfg(not(Py_3_12))]
    py.detach(|| ());
    #[cfg(Py_GIL_DISABLED)]
    if !can_suspend() {
        return Err(PyRuntimeError::new_err(
            "native free-threaded loops require CPython 3.14.11 or 3.15.3 or later",
        ));
    }
    #[cfg(Py_3_12)]
    {
        let breaker = layout::breaker();
        if !breaker.is_set() {
            return Ok(());
        }
        #[cfg(Py_GIL_DISABLED)]
        if breaker.stop_requested() {
            // Patched CPython acknowledges the stop during detach and parks on reattach.
            py.detach(|| ());
        }
        #[cfg(not(Py_GIL_DISABLED))]
        if layout::gil_drop_requested(breaker) {
            // Releasing the GIL honors the request: the releasing thread
            // waits until the asking thread has taken it.
            py.detach(|| ());
        }
    }
    py.check_signals()
}

#[cfg(Py_GIL_DISABLED)]
pub(crate) fn can_suspend() -> bool {
    // Earlier patch releases do not acknowledge stop requests during detach.
    // SAFETY: CPython exports this immutable interpreter version.
    let version = unsafe { ffi::Py_Version };
    (0x030e_0bf0..0x030f_0000).contains(&version) || version >= 0x030f_03f0
}
