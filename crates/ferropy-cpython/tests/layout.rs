//! Check each hand-written layout read against `CPython`'s public API, on
//! the release the crate links. A new release or build must pass these.

#![cfg(not(no_python))]

mod support;

use std::ffi::CString;

use pyo3::{
    Bound, PyAny,
    types::{PyAnyMethods as _, PyDict, PyInt},
};

use ferropy_cpython::Int;

// The reads assume 30-bit digits, as every supported build uses.
#[test]
fn ints_have_30_bit_digits() {
    support::python(|py| {
        let bits: u32 = py
            .eval(c"__import__('sys').int_info.bits_per_digit", None, None)
            .unwrap()
            .extract()
            .unwrap();
        assert_eq!(bits, 30);
    });
}

// The inline read finds the value of every exact int with one digit, and
// leaves every other int to the C API.
#[test]
fn compact_ints_read_as_the_c_api_reads_them() {
    support::python(|py| {
        let globals = PyDict::new(py);
        let code = "class Sub(int): pass\nvalues = [0, 1, -1, 2**30 - 1, -(2**30 - 1), 2**30, -2**30, 2**62, -2**62, 2**100, -2**100, True, False, Sub(5)]";
        py.run(&CString::new(code).unwrap(), Some(&globals), None)
            .unwrap();
        let values: Vec<Bound<'_, PyAny>> = globals.get_item("values").unwrap().extract().unwrap();
        for value in values {
            let exact = value.is_exact_instance_of::<PyInt>();
            let one_digit = exact && value.abs().unwrap().lt(1_i64 << 30).unwrap();
            let expected = one_digit.then(|| value.extract::<i64>().unwrap());
            assert_eq!(Int::from(value.clone()).fast(), expected, "{value}");
        }
    });
}
