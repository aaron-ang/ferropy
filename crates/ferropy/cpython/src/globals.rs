//! Global names, looked up as `LOAD_GLOBAL` looks them up: in the module's
//! dict, then in the builtins dict.

use std::ffi::CStr;

use pyo3::{
    Bound, Py, PyAny, PyErr, PyResult, Python,
    exceptions::PyNameError,
    ffi,
    sync::{Interned, PyOnceLock},
    types::{
        PyAnyMethods as _, PyCFunction, PyDict, PyDictMethods as _, PyModule, PyModuleMethods as _,
        PyString,
    },
};

#[cfg(Py_3_15)]
use crate::capi;
use crate::errors;

/// One global name that native code reads.
pub struct Global {
    name: Interned,
}

impl Global {
    /// A global read of `name`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name: Interned::new(name),
        }
    }

    /// Read the name from `globals`, then `builtins`. Both must be exact
    /// dicts, as the module dicts that ferropy creates are: the lookup reads
    /// them as dicts and never calls a subclass's `__getitem__`.
    ///
    /// # Errors
    ///
    /// Raises `NameError` as `CPython` does if neither dict binds the name,
    /// or the error that a lookup raises.
    pub fn load<'py>(
        &self,
        globals: &Bound<'py, PyDict>,
        builtins: &Bound<'py, PyDict>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.lookup(globals.py(), globals, builtins)
    }

    fn lookup<'py>(
        &self,
        py: Python<'py>,
        globals: &Bound<'py, PyDict>,
        builtins: &Bound<'py, PyDict>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let name = self.name.get(py);
        if let Some(value) = globals.get_item(name)? {
            return resolve_lazy(globals, name, value);
        }
        if let Some(value) = builtins.get_item(name)? {
            return resolve_lazy(builtins, name, value);
        }
        Err(name_error(py, name.as_any()))
    }
}

// Resolve a lazy import, as `LOAD_GLOBAL` does, and replace it in the
// `namespace` that holds it, unless the import changed the name there. A
// failed resolution raises and leaves the lazy object in place.
#[cfg(Py_3_15)]
fn resolve_lazy<'py>(
    namespace: &Bound<'py, PyDict>,
    name: &Bound<'py, PyString>,
    value: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    // Importing `types` for its `LazyImportType` would call the program's
    // `__import__`.
    if value.get_type_ptr() != &raw mut capi::PyLazyImport_Type {
        return Ok(value);
    }
    let resolved = value.call_method0("resolve")?;
    if namespace
        .get_item(name)?
        .is_some_and(|current| current.is(&value))
    {
        namespace.set_item(name, &resolved)?;
    }
    Ok(resolved)
}

#[cfg(not(Py_3_15))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "matches the lazy-import resolution on 3.15"
)]
fn resolve_lazy<'py>(
    _: &Bound<'py, PyDict>,
    _: &Bound<'py, PyString>,
    value: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    Ok(value)
}

// `_PyEval_FormatExcCheckArg`: the message, with the name in `name` for
// the traceback's suggestions.
fn name_error(py: Python<'_>, name: &Bound<'_, PyAny>) -> PyErr {
    let exc = (|| {
        let exc = py
            .get_type::<PyNameError>()
            .call1((format!("name '{name}' is not defined"),))?;
        exc.setattr("name", name)?;
        errors::raise(py, &exc)
    })();
    exc.unwrap_or_else(|err| err)
}

/// The builtins that code running in `globals` sees, as
/// `_PyEval_BuiltinsFromGlobals` finds them when a function is created.
///
/// # Errors
///
/// Returns the error that reading `__builtins__` raises, or `TypeError` if
/// the builtins are not a dict.
pub fn builtins<'py>(globals: &Bound<'py, PyDict>) -> PyResult<Bound<'py, PyDict>> {
    let py = globals.py();
    let builtins = match globals.get_item("__builtins__")? {
        Some(builtins) => builtins,
        // The calling frame's builtins, or the interpreter's without one.
        // SAFETY: the GIL is held, and the call returns a borrowed reference
        // that is never null.
        None => unsafe { Bound::from_borrowed_ptr(py, ffi::PyEval_GetBuiltins()) },
    };
    match builtins.cast_into::<PyModule>() {
        Ok(module) => Ok(module.dict()),
        Err(error) => Ok(error.into_inner().cast_into::<PyDict>()?),
    }
}

/// Whether `function` is the builtin `len`, fetched once from the builtins
/// module. Rebinding `len` anywhere changes which object code loads, never
/// which object this compares against.
pub(crate) fn is_len(function: &Bound<'_, PyAny>) -> bool {
    static LEN: PyOnceLock<Option<Py<PyAny>>> = PyOnceLock::new();
    LEN.get_or_init(function.py(), || builtin(function.py(), c"len"))
        .as_ref()
        .is_some_and(|len| function.is(len))
}

/// The builtin function `name`, or `None` when the builtins module's
/// attribute is any other object, such as one that code has already bound
/// in its place.
fn builtin(py: Python<'_>, name: &CStr) -> Option<Py<PyAny>> {
    let module = PyModule::import(py, "builtins").ok()?;
    let function = module.getattr(name.to_str().ok()?).ok()?;
    if !function.is_exact_instance_of::<PyCFunction>() {
        return None;
    }
    let raw = function.as_ptr().cast::<ffi::PyCFunctionObject>();
    // SAFETY: the GIL is held and an exact builtin function is a
    // `PyCFunctionObject`, whose method definition outlives it.
    let genuine = unsafe {
        (*raw).m_self == module.as_ptr() && CStr::from_ptr((*(*raw).m_ml).ml_name) == name
    };
    genuine.then(|| function.unbind())
}
