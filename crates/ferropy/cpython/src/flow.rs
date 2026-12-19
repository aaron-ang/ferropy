//! How a block of a `try` statement ends.
//!
//! Native code runs each block of a `try` statement in a closure, so that
//! `?` stops the block rather than the function. A `return`, `break` or
//! `continue` that leaves the closure becomes a [`Flow`], which the code
//! after the statement carries out once its `finally` block has run.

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
