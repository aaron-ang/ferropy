//! Stop the process when native code that `CPython` called panics.

use std::panic::{self, AssertUnwindSafe};

use pyo3::ffi;

/// Run `body`, the work of an `extern "C"` function that `CPython` calls,
/// such as a vectorcall entry or a module's exec function.
///
/// A panic is a bug in ferropy, and may leave native state half updated, so
/// Python code must not catch it and go on. After the panic hook prints the
/// panic, this ends the process through `Py_FatalError`, which prints the
/// Python stacks and aborts.
pub fn guard<R>(body: impl FnOnce() -> R) -> R {
    match panic::catch_unwind(AssertUnwindSafe(body)) {
        Ok(result) => result,
        // SAFETY: `Py_FatalError` takes a NUL-terminated message and never
        // returns.
        Err(_) => unsafe {
            ffi::Py_FatalError(c"ferropy internal error: native code panicked".as_ptr())
        },
    }
}
