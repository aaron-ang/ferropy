use std::{env, ffi::OsString, iter};

use pyo3::{PyResult, Python, types::PyAnyMethods as _};

pub(super) unsafe fn take(delimited_home: bool) -> Vec<(&'static str, OsString)> {
    let mut saved = Vec::new();
    unsafe {
        for name in iter::once("PYTHONEXECUTABLE").chain(delimited_home.then_some("PYTHONHOME")) {
            if let Some(value) = env::var_os(name)
                && !value.is_empty()
            {
                saved.push((name, value));
                env::remove_var(name);
            }
        }
        // CPython consumes this launcher variable during path calculation.
        env::remove_var("__PYVENV_LAUNCHER__");
    }
    saved
}

pub(super) fn restore(py: Python<'_>, saved: Vec<(&str, OsString)>) -> PyResult<()> {
    if saved.is_empty() {
        return Ok(());
    }
    let environ = py.import("os")?.getattr("environ")?;
    for (name, value) in saved {
        environ.set_item(name, value)?;
    }
    Ok(())
}
