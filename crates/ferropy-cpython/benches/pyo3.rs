//! Measure `PyO3`'s safe calls against raw C API calls, to decide where the
//! crate needs `pyo3::ffi`.
//!
//! Each pair runs the same work both ways. The raw side uses owned
//! pointers, a zero-size error and borrowed list items.

#![allow(unsafe_code, clippy::missing_safety_doc)]

use std::{
    mem::ManuallyDrop,
    ptr::{self, NonNull},
};

use divan::Bencher;
use pyo3::{
    Bound, PyAny, PyErr, PyResult, Python,
    exceptions::{PyOverflowError, PyValueError},
    ffi,
    types::{PyAnyMethods as _, PyDict, PyInt, PyList, PyListMethods as _, PyString},
};

use ferropy_cpython::{Int, errors};

fn main() {
    Python::initialize();
    divan::main();
}

const N: i64 = 1000;

fn python<R>(bench: impl for<'py> FnOnce(Python<'py>) -> R) -> R {
    Python::attach(bench)
}

fn list(py: Python<'_>) -> Bound<'_, PyList> {
    PyList::new(py, (0..N).map(|i| i * 7 - 3000)).unwrap()
}

// Raw owned handles.
struct Raised;
struct Owned(NonNull<ffi::PyObject>);

impl Owned {
    unsafe fn new(p: *mut ffi::PyObject) -> Result<Self, Raised> {
        NonNull::new(p).map(Self).ok_or(Raised)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { ffi::Py_DECREF(self.0.as_ptr()) }
    }
}

/// Read each item of a list of ints as an `i64`.
mod read_ints {
    use super::*;

    /// `Int::fast`: the inline compact-int read of the layout module.
    #[divan::bench]
    fn inline_layout(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            bencher.bench_local(|| {
                let mut sum = 0i64;
                for item in xs.iter() {
                    sum = sum.wrapping_add(Int::from(item).fast().unwrap());
                }
                sum
            });
        });
    }

    /// `PyO3`'s `extract::<i64>`, which calls `PyLong_AsLong`.
    #[divan::bench]
    fn pyo3_extract(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            bencher.bench_local(|| {
                let mut sum = 0i64;
                for item in xs.iter() {
                    sum = sum.wrapping_add(item.extract::<i64>().unwrap());
                }
                sum
            });
        });
    }
}

/// Iterate a list of 1000 ints, reading each with the inline read.
mod list_items {
    use super::*;

    /// `PyList::get_item`, which returns a new reference.
    #[divan::bench]
    fn pyo3_get_item(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            bencher.bench_local(|| {
                let mut sum = 0i64;
                let mut index = 0;
                while index < xs.len() {
                    let item = xs.get_item(index).unwrap();
                    sum = sum.wrapping_add(Int::from(item).fast().unwrap());
                    index += 1;
                }
                sum
            });
        });
    }

    /// `PyO3`'s list iterator, which also returns new references.
    #[divan::bench]
    fn pyo3_iter(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            bencher.bench_local(|| {
                let mut sum = 0i64;
                for item in xs.iter() {
                    sum = sum.wrapping_add(Int::from(item).fast().unwrap());
                }
                sum
            });
        });
    }

    /// `PyList::get_item_unchecked`, a new reference without the bounds
    /// check. `PyO3` 0.30 has no borrowed-item accessor.
    #[divan::bench]
    fn pyo3_unchecked(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            bencher.bench_local(|| {
                let mut sum = 0i64;
                let mut index = 0;
                while index < xs.len() {
                    let item = unsafe { xs.get_item_unchecked(index) };
                    sum = sum.wrapping_add(Int::from(item).fast().unwrap());
                    index += 1;
                }
                sum
            });
        });
    }

    /// A `PyList_GET_ITEM` loop, with no reference counting.
    #[divan::bench]
    fn raw(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            let raw = xs.as_ptr();
            bencher.bench_local(|| unsafe {
                let mut sum = 0i64;
                let mut index = 0;
                while index < ffi::PyList_GET_SIZE(raw) {
                    let item = ffi::PyList_GET_ITEM(raw, index);
                    // A borrowed reference: no increment, and no decrement.
                    let item = ManuallyDrop::new(Int::from(Bound::from_owned_ptr(py, item)));
                    sum = sum.wrapping_add(item.fast().unwrap());
                    index += 1;
                }
                sum
            });
        });
    }
}

/// `s += x * k` over a list of ints, with every operation returning a result
/// that can fail.
mod total {
    use super::*;

    fn total<'py>(py: Python<'py>, xs: &Bound<'py, PyList>, k: &Int<'py>) -> PyResult<Int<'py>> {
        let mut s = Int::from(0);
        for x in xs.iter() {
            s = s.iadd(py, &Int::from(x).mul(py, k)?)?;
        }
        Ok(s)
    }

    /// `PyResult` and `PyErr`.
    #[divan::bench]
    fn pyo3_result(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            let k = Int::from(3);
            bencher.bench_local(|| total(py, &xs, &k).unwrap().fast());
        });
    }

    // The same arithmetic with a zero-size error.
    #[inline]
    fn mul(x: i64, y: i64) -> Result<i64, Raised> {
        x.checked_mul(y).ok_or(Raised)
    }

    #[inline]
    fn add(x: i64, y: i64) -> Result<i64, Raised> {
        x.checked_add(y).ok_or(Raised)
    }

    fn total_raw(xs: &Bound<'_, PyList>, k: i64) -> Result<i64, Raised> {
        let mut s = 0;
        for x in xs.iter() {
            s = add(s, mul(Int::from(x).fast().ok_or(Raised)?, k)?)?;
        }
        Ok(s)
    }

    // The same arithmetic with `PyErr`, raising `OverflowError`.
    #[cold]
    fn overflow() -> PyErr {
        PyOverflowError::new_err("overflow")
    }

    #[inline]
    fn mul_pyo3(x: i64, y: i64) -> PyResult<i64> {
        x.checked_mul(y).ok_or_else(overflow)
    }

    #[inline]
    fn add_pyo3(x: i64, y: i64) -> PyResult<i64> {
        x.checked_add(y).ok_or_else(overflow)
    }

    fn total_pyo3_i64(xs: &Bound<'_, PyList>, k: i64) -> PyResult<i64> {
        let mut s = 0;
        for x in xs.iter() {
            s = add_pyo3(s, mul_pyo3(Int::from(x).fast().ok_or_else(overflow)?, k)?)?;
        }
        Ok(s)
    }

    /// `PyResult` around the plain `i64` arithmetic that `raw_result` runs.
    #[divan::bench]
    fn pyo3_result_i64(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            bencher.bench_local(|| total_pyo3_i64(&xs, 3).ok());
        });
    }

    /// A `Result<_, Raised>` on raw pointers.
    #[divan::bench]
    fn raw_result(bencher: Bencher) {
        python(|py| {
            let xs = list(py);
            bencher.bench_local(|| total_raw(&xs, 3).ok());
        });
    }
}

/// Call a Python function `f(a, b)` and a method `s.startswith(p)`.
mod calls {
    use super::*;

    fn function(py: Python<'_>) -> Bound<'_, PyAny> {
        let globals = PyDict::new(py);
        py.run(c"def f(a, b):\n    return a", Some(&globals), None)
            .unwrap();
        globals.get_item("f").unwrap()
    }

    #[divan::bench]
    fn pyo3_function(bencher: Bencher) {
        python(|py| {
            let f = function(py);
            let (a, b) = (PyInt::new(py, 1), PyInt::new(py, 2));
            bencher.bench_local(|| f.call1((&a, &b)).unwrap());
        });
    }

    #[divan::bench]
    fn raw_function(bencher: Bencher) {
        python(|py| {
            let f = function(py);
            let (a, b) = (PyInt::new(py, 1), PyInt::new(py, 2));
            bencher.bench_local(|| unsafe {
                let args = [a.as_ptr(), b.as_ptr()];
                Owned::new(ffi::PyObject_Vectorcall(
                    f.as_ptr(),
                    args.as_ptr(),
                    2,
                    ptr::null_mut(),
                ))
                .ok()
            });
        });
    }

    #[divan::bench]
    fn pyo3_method(bencher: Bencher) {
        python(|py| {
            let s = PyString::new(py, "abc");
            let prefix = PyString::new(py, "a");
            let name = pyo3::intern!(py, "startswith");
            bencher.bench_local(|| s.call_method1(name, (&prefix,)).unwrap());
        });
    }

    #[divan::bench]
    fn raw_method(bencher: Bencher) {
        python(|py| {
            let s = PyString::new(py, "abc");
            let prefix = PyString::new(py, "a");
            let name = pyo3::intern!(py, "startswith");
            bencher.bench_local(|| unsafe {
                let args = [s.as_ptr(), prefix.as_ptr()];
                Owned::new(ffi::PyObject_VectorcallMethod(
                    name.as_ptr(),
                    args.as_ptr(),
                    2 | ffi::PY_VECTORCALL_ARGUMENTS_OFFSET,
                    ptr::null_mut(),
                ))
                .ok()
            });
        });
    }
}

/// The error path: `int(s)` raises `ValueError`, which an `except ValueError`
/// clause catches.
mod errors_path {
    use super::*;

    fn text(py: Python<'_>) -> Bound<'_, PyAny> {
        PyString::new(py, "not a number").into_any()
    }

    /// `PyResult`, `PyErr` and the crate's `matches` and `handling`.
    #[divan::bench]
    fn pyo3_result(bencher: Bencher) {
        python(|py| {
            let s = text(py);
            let class = py.get_type::<PyValueError>().into_any();
            bencher.bench_local(|| {
                let parsed: PyResult<Bound<'_, PyAny>> =
                    unsafe { Bound::from_owned_ptr_or_err(py, ffi::PyNumber_Long(s.as_ptr())) };
                match parsed {
                    Ok(_) => 0,
                    Err(err) => errors::handling(py, &err, || {
                        Ok(if errors::matches(py, &err, &class)? {
                            1
                        } else {
                            2
                        })
                    })
                    .unwrap(),
                }
            });
        });
    }

    /// The handled-exception push and pop on raw pointers, which
    /// need 3.12's `PyErr_GetRaisedException`.
    #[cfg(Py_3_12)]
    #[divan::bench]
    fn raw(bencher: Bencher) {
        python(|py| {
            let s = text(py);
            bencher.bench_local(|| unsafe {
                if Owned::new(ffi::PyNumber_Long(s.as_ptr())).is_ok() {
                    return 0;
                }
                let exc = ffi::PyErr_GetRaisedException();
                let matched = ffi::PyErr_GivenExceptionMatches(exc, ffi::PyExc_ValueError) != 0;
                let previous = ffi::PyErr_GetHandledException();
                ffi::PyErr_SetHandledException(exc);
                ffi::PyErr_SetHandledException(previous);
                ffi::Py_XDECREF(previous);
                ffi::Py_DECREF(exc);
                if matched { 1 } else { 2 }
            });
        });
    }
}
