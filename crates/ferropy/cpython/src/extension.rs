//! Expose a native body through its original Python function's metadata.

use std::ptr;

#[cfg(all(windows, not(Py_3_12)))]
use pyo3::exceptions::PyRecursionError;
use pyo3::{
    Bound, Py, PyAny, PyResult, PyTraverseError, PyVisit, Python,
    exceptions::{PyImportError, PyOverflowError, PyRuntimeError, PyTypeError},
    ffi, intern, pyclass, pymethods,
    types::{
        PyAnyMethods as _, PyDict, PyDictMethods as _, PyFunction, PyTuple, PyTupleMethods as _,
    },
};

use crate::capi;

#[cfg(all(windows, not(Py_3_12)))]
#[path = "layout/recursion/stack.rs"]
mod stack;

/// A vectorcall entry that implements a retained Python function.
pub type Entry = ffi::vectorcallfunc;

/// Wrap a Python function with its native vectorcall implementation.
///
/// # Errors
///
/// Returns an error if the function's code differs from the reference, the
/// reference cannot be read, or allocation fails.
///
/// # Safety
///
/// `reference` must contain compiler-owned marshal data for this interpreter.
/// `entry` must implement its signature and code through the vectorcall protocol,
/// preserving Python's exception convention.
pub unsafe fn wrap(
    function: &Bound<'_, PyAny>,
    reference: &[u8],
    entry: Entry,
) -> PyResult<Py<PyAny>> {
    function
        .cast::<PyFunction>()
        .map_err(|_| PyImportError::new_err("the native binding is no longer a Python function"))?;
    let py = function.py();
    let code = function.getattr(intern!(py, "__code__"))?;
    let length = reference
        .len()
        .try_into()
        .map_err(|_| PyOverflowError::new_err("the reference code is too large"))?;
    // SAFETY: the caller supplies this interpreter's compiler-owned marshal
    // data, and the slice remains live throughout the read.
    let expected = unsafe {
        Bound::from_owned_ptr_or_err(
            py,
            ffi::PyMarshal_ReadObjectFromString(reference.as_ptr().cast(), length),
        )?
    };
    if !code.eq(expected)? {
        return Err(PyImportError::new_err(
            "the function's code differs from the compiled reference",
        ));
    }
    Py::new(
        py,
        NativeFunction {
            function: Some(function.clone().unbind()),
            code: Some(code.unbind()),
            entry,
        },
    )
    .map(Py::into_any)
}

/// Give a native method the descriptor that `CPython` gives a Python function
/// of its name: `staticmethod` for `__new__`, and `classmethod` for the other
/// methods that a class body converts. Any other value is returned unchanged,
/// so a descriptor the source applies itself still works.
///
/// # Errors
///
/// Returns an error if the descriptor cannot be built.
pub fn implicit<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = value.py();
    let Ok(native) = value.cast::<NativeFunction>() else {
        return Ok(value.clone());
    };
    let name = native
        .borrow()
        .function(py)?
        .getattr(intern!(py, "__name__"))?;
    let kind = if name.eq("__new__")? {
        intern!(py, "staticmethod")
    } else {
        intern!(py, "classmethod")
    };
    py.import(intern!(py, "builtins"))?
        .getattr(kind)?
        .call1((value,))
}

#[pyclass(module = "ferropy", weakref)]
struct NativeFunction {
    function: Option<Py<PyAny>>,
    code: Option<Py<PyAny>>,
    entry: Entry,
}

impl NativeFunction {
    fn function<'py>(&self, py: Python<'py>) -> PyResult<&Bound<'py, PyAny>> {
        self.function
            .as_ref()
            .map(|function| function.bind(py))
            .ok_or_else(|| PyRuntimeError::new_err("the native function has been cleared"))
    }
}

#[pymethods]
impl NativeFunction {
    #[pyo3(signature = (*args, **kwargs))]
    fn __call__(
        &self,
        py: Python<'_>,
        args: &Bound<'_, PyTuple>,
        kwargs: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let function = self.function(py)?;
        let mut values: Vec<_> = args.iter().collect();
        let names = kwargs
            .map(|kwargs| {
                let mut names = Vec::with_capacity(kwargs.len());
                for (key, value) in kwargs {
                    names.push(key);
                    values.push(value);
                }
                PyTuple::new(py, names)
            })
            .transpose()?;
        let pointers: Vec<_> = values.iter().map(Bound::as_ptr).collect();
        let names = names.as_ref().map_or(ptr::null_mut(), Bound::as_ptr);
        // Tuple allocation can run GC callbacks that replace the function's code.
        let current = function.getattr(intern!(py, "__code__"))?;
        if !self
            .code
            .as_ref()
            .is_some_and(|code| current.is(code.bind(py)))
        {
            return function.call(args, kwargs).map(Bound::unbind);
        }
        #[cfg(all(windows, not(Py_3_12)))]
        if stack::exhausted() {
            return Err(PyRecursionError::new_err(
                "maximum recursion depth exceeded",
            ));
        }
        // SAFETY: wrap's caller supplies the matching entry. The original
        // function still has that code, and these owned objects hold every
        // argument and keyword name alive for the vectorcall.
        unsafe {
            Bound::from_owned_ptr_or_err(
                py,
                (self.entry)(function.as_ptr(), pointers.as_ptr(), args.len(), names),
            )
            .map(Bound::unbind)
        }
    }

    #[getter]
    fn __wrapped__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(self.function(py)?.clone().unbind())
    }

    #[getter]
    fn __module__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.__getattr__(py, "__module__")
    }

    #[getter]
    fn __doc__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.__getattr__(py, "__doc__")
    }

    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        self.function(py)?.getattr(name).map(Bound::unbind)
    }

    fn __setattr__(&self, py: Python<'_>, name: &str, value: &Bound<'_, PyAny>) -> PyResult<()> {
        self.function(py)?.setattr(name, value)
    }

    fn __delattr__(&self, py: Python<'_>, name: &str) -> PyResult<()> {
        self.function(py)?.delattr(name)
    }

    fn __get__(
        slf: &Bound<'_, Self>,
        instance: &Bound<'_, PyAny>,
        owner: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        if instance.is_none() {
            if owner.is_none_or(Bound::is_none) {
                return Err(PyTypeError::new_err("__get__(None, None) is invalid"));
            }
            return Ok(slf.clone().into_any().unbind());
        }
        // SAFETY: both arguments are live objects; the first is callable.
        unsafe {
            Bound::from_owned_ptr_or_err(
                slf.py(),
                capi::PyMethod_New(slf.as_ptr(), instance.as_ptr()),
            )
            .map(Bound::unbind)
        }
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.function(py)?
            .repr()
            .map(|value| value.into_any().unbind())
    }

    fn __reduce__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.__getattr__(py, "__qualname__")
    }

    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        visit.call(&self.function)?;
        visit.call(&self.code)
    }

    fn __clear__(&mut self) {
        self.function = None;
        self.code = None;
    }
}
