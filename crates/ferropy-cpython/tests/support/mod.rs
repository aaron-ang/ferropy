//! Run a test in the interpreter that the crate links.

// Each binary uses only some of the helpers.
#![allow(dead_code)]

use std::{env, ffi::CString};

use pyo3::{
    Bound, PyAny, Python,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _},
};

/// Run `test` with the GIL held, after checking that the interpreter is
/// the release that `FERROPY_TEST_PYTHON` names, if any.
pub fn python<R>(test: impl for<'py> FnOnce(Python<'py>) -> R) -> R {
    Python::initialize();
    Python::attach(|py| {
        if let Ok(expected) = env::var("FERROPY_TEST_PYTHON") {
            let info = py.import("sys").unwrap().getattr("version_info").unwrap();
            let (major, minor): (u8, u8) = (
                info.getattr("major").unwrap().extract().unwrap(),
                info.getattr("minor").unwrap().extract().unwrap(),
            );
            assert_eq!(
                format!("{major}.{minor}"),
                expected,
                "PYO3_PYTHON names another release"
            );
        }
        test(py)
    })
}

/// Run `code` in the namespace `globals` and return what it binds to
/// `result`.
pub fn run<'py>(py: Python<'py>, globals: &Bound<'py, PyDict>, code: &str) -> Bound<'py, PyAny> {
    py.run(&CString::new(code).unwrap(), Some(globals), None)
        .unwrap();
    globals.get_item("result").unwrap().unwrap()
}
