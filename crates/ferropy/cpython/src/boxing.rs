//! Box runtime values where they leave native code for Python.
//!
//! `PyO3` already converts floats, bools and strings, so only runtime ints
//! need code here.

use pyo3::{Bound, IntoPyObject as _, PyAny, PyResult, Python};

use ferropy_runtime::PyInt;

/// A runtime int as a Python `int`. `PyO3` converts a big int through
/// `PyLong_FromNativeBytes` on 3.13 and later and `_PyLong_FromByteArray`
/// before.
///
/// # Errors
///
/// Raises `MemoryError` if a big int cannot be allocated.
pub fn int<'py>(py: Python<'py>, value: &PyInt) -> PyResult<Bound<'py, PyAny>> {
    if let Some(big) = value.big() {
        return Ok(big.into_pyobject(py)?.into_any());
    }
    let small = value.small().unwrap_or_default();
    Ok(small
        .into_pyobject(py)
        .unwrap_or_else(|never| match never {})
        .into_any())
}
