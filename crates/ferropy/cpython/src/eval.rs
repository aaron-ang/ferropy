//! What native loops do where the eval loop checks its eval breaker, at
//! each backward jump.

use pyo3::{PyResult, Python};

#[cfg(all(Py_3_12, not(Py_GIL_DISABLED)))]
use crate::layout;

/// Run what `CPython`'s eval loop runs at a backward jump: give up the GIL
/// if another thread asked for it, so threads take turns as they do in
/// Python loops, then run the signal handlers, as a Python loop does.
///
/// # Errors
///
/// Returns the error that a signal handler raises, such as
/// `KeyboardInterrupt`.
#[inline]
pub fn back_edge(py: Python<'_>) -> PyResult<()> {
    #[cfg(all(Py_3_12, not(Py_GIL_DISABLED)))]
    if layout::gil_drop_requested() {
        // Releasing the GIL honors the request: the releasing thread waits
        // until the asking thread has taken it.
        py.detach(|| ());
    }
    py.check_signals()
}
