//! Run a test in the interpreter that the crate links.

use std::env;

use pyo3::{Python, types::PyAnyMethods as _};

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
