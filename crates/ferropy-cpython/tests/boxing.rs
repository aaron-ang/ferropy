//! Runtime values box to the `CPython` objects that equal them.

#![cfg(not(no_python))]

mod support;

use pyo3::types::{PyAnyMethods as _, PyInt};

use ferropy_cpython::box_int;

#[test]
fn runtime_ints_box_to_equal_python_ints() {
    support::python(|py| {
        for text in [
            "0",
            "-1",
            "9223372036854775807",
            "-9223372036854775808",
            "9223372036854775808",
            "-340282366920938463463374607431768211457",
        ] {
            let value: ferropy_runtime::PyInt = text.parse().unwrap();
            let boxed = box_int(py, &value).unwrap();
            assert_eq!(boxed.repr().unwrap().to_string(), text);
            assert!(boxed.is_exact_instance_of::<PyInt>());
        }
    });
}
