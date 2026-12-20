//! What native loops do where the eval loop checks its eval breaker, at
//! each backward jump.

use pyo3::{PyResult, Python};

#[cfg(Py_3_12)]
use crate::layout;

/// Honor pending interpreter work and let waiting threads run at a backward
/// jump. Python 3.12 and later check the eval breaker first; 3.11 releases
/// the GIL every time. Pending signal handlers run as in a Python loop.
///
/// # Errors
///
/// Returns the error that a signal handler raises, such as
/// `KeyboardInterrupt`.
#[inline]
pub fn back_edge(py: Python<'_>) -> PyResult<()> {
    #[cfg(not(Py_3_12))]
    py.detach(|| ());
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
