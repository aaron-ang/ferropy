//! What native loops do where the eval loop checks its eval breaker, at
//! each backward jump.

use pyo3::{PyResult, Python};

#[cfg(Py_3_12)]
use crate::layout;

/// Run what `CPython`'s eval loop runs at a backward jump. It reads the
/// eval breaker and does nothing more unless the breaker is set. Then it
/// gives up the GIL if another thread asked for it, so threads take turns
/// as they do in Python loops, and runs the signal handlers, as a Python
/// loop does.
///
/// # Errors
///
/// Returns the error that a signal handler raises, such as
/// `KeyboardInterrupt`.
#[inline]
pub fn back_edge(py: Python<'_>) -> PyResult<()> {
    #[cfg(Py_3_12)]
    {
        let breaker = layout::breaker();
        if !breaker.is_set() {
            return Ok(());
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
