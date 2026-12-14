//! Extension modules linked into the host that `CPython` must register as
//! built in. The build script generates the table from the distribution.

use std::ffi::CStr;

use pyo3::ffi::PyObject;

include!(concat!(env!("OUT_DIR"), "/inittab.rs"));
