//! Try blocks run in closures returning `PyResult<Flow>`, so `?` exits the
//! block. Defer `return`, `break`, and `continue` until `finally` finishes.

use pyo3::{Bound, PyAny};

/// How a block ended, other than by raising.
#[derive(Debug)]
pub enum Flow<'py> {
    /// It ran to its end.
    Next,
    /// It returned the value.
    Return(Bound<'py, PyAny>),
    /// It broke out of the loop with this number.
    Break(u32),
    /// It continued the loop with this number.
    Continue(u32),
}
