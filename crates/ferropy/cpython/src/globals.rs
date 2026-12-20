//! Global names, looked up as `LOAD_GLOBAL` looks them up: in the module's
//! dict, then in the builtins dict.
//!
//! On 3.12 and later, a dict watcher counts every change to a dict that a
//! lookup read, and each name caches its value until the count moves, so
//! rebinding a global or a builtin takes effect at once. 3.11 has no dict
//! watchers and looks names up on every access.
//!
//! A watcher runs before its dict changes. The GIL keeps a lookup from
//! running between the count moving and the change landing, so no lookup
//! caches a stale value under the new count. A free-threaded build has no
//! such guarantee, so native code must not run there until the cache is
//! made safe without the GIL.

use std::ffi::CStr;
#[cfg(Py_3_12)]
use std::sync::{Mutex, MutexGuard, PoisonError};

use pyo3::{
    Bound, Py, PyAny, PyErr, PyResult, Python,
    exceptions::PyNameError,
    ffi,
    sync::{Interned, PyOnceLock},
    types::{
        PyAnyMethods as _, PyCFunction, PyDict, PyDictMethods as _, PyModule, PyModuleMethods as _,
    },
};

use crate::errors;

/// One global name that native code reads, with its cached value.
pub struct Global {
    name: Interned,
    #[cfg(Py_3_12)]
    cache: Mutex<Option<Cached>>,
}

// The changes counted when the value was read, and the dicts it was read
// from, compared by identity.
#[cfg(Py_3_12)]
struct Cached {
    changes: u64,
    globals: usize,
    builtins: usize,
    value: Py<PyAny>,
}

impl Global {
    /// A global read of `name`.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name: Interned::new(name),
            #[cfg(Py_3_12)]
            cache: Mutex::new(None),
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
        let py = globals.py();
        #[cfg(not(Py_3_12))]
        return self.lookup(py, globals, builtins);
        #[cfg(Py_3_12)]
        {
            let key = (globals.as_ptr() as usize, builtins.as_ptr() as usize);
            if let Some(cached) = &*self.lock()
                && cached.changes == watcher::changes()
                && (cached.globals, cached.builtins) == key
            {
                return Ok(cached.value.bind(py).clone());
            }
            // Watch the dicts before the lookup, which can run Python code
            // that changes them. Without a watcher, as when every slot is
            // taken, load uncached: `LOAD_GLOBAL` cannot fail that way.
            let watched = watcher::watch(globals) && watcher::watch(builtins);
            let changes = watcher::changes();
            let value = self.lookup(py, globals, builtins)?;
            if watched {
                let cached = Cached {
                    changes,
                    globals: key.0,
                    builtins: key.1,
                    value: value.clone().unbind(),
                };
                // Drop the replaced value after the lock is released, since
                // its finalizer can run Python code.
                let replaced = self.lock().replace(cached);
                drop(replaced);
            }
            Ok(value)
        }
    }

    // The lock is never held while Python code runs, so a thread that
    // waits for it never waits while holding the GIL that the holder needs.
    #[cfg(Py_3_12)]
    fn lock(&self) -> MutexGuard<'_, Option<Cached>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cold]
    fn lookup<'py>(
        &self,
        py: Python<'py>,
        globals: &Bound<'py, PyDict>,
        builtins: &Bound<'py, PyDict>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let name = self.name.get(py);
        if let Some(value) = globals.get_item(name)? {
            return Ok(value);
        }
        if let Some(value) = builtins.get_item(name)? {
            return Ok(value);
        }
        Err(name_error(py, name.as_any()))
    }
}

// `_PyEval_FormatExcCheckArg`: the message, with the name in `name` for
// the traceback's suggestions.
fn name_error(py: Python<'_>, name: &Bound<'_, PyAny>) -> PyErr {
    let exc = (|| {
        let exc = py
            .get_type::<PyNameError>()
            .call1((format!("name '{name}' is not defined"),))?;
        exc.setattr("name", name)?;
        Ok(errors::raise(py, &exc))
    })();
    exc.unwrap_or_else(|err: PyErr| err)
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

#[cfg(Py_3_12)]
mod watcher {
    use std::{
        ffi::c_int,
        sync::atomic::{AtomicU64, Ordering},
    };

    use pyo3::{Bound, PyErr, ffi, sync::PyOnceLock, types::PyDict};

    use crate::capi;

    static CHANGES: AtomicU64 = AtomicU64::new(0);
    static WATCHER: PyOnceLock<Option<c_int>> = PyOnceLock::new();

    // Every event, including a dict's deallocation, may change what a
    // cached lookup would find.
    unsafe extern "C" fn changed(
        _: c_int,
        _: *mut ffi::PyObject,
        _: *mut ffi::PyObject,
        _: *mut ffi::PyObject,
    ) -> c_int {
        CHANGES.fetch_add(1, Ordering::Relaxed);
        0
    }

    pub(super) fn changes() -> u64 {
        CHANGES.load(Ordering::Relaxed)
    }

    // Whether `dict` is watched. The watcher is registered once: if every
    // slot is taken, no dict is ever watched, and the error is cleared.
    pub(super) fn watch(dict: &Bound<'_, PyDict>) -> bool {
        let py = dict.py();
        let watcher = *WATCHER.get_or_init(py, || {
            // SAFETY: the GIL is held and the callback never fails.
            let watcher = unsafe { capi::PyDict_AddWatcher(changed) };
            (watcher >= 0).then_some(watcher).or_else(|| {
                PyErr::take(py);
                None
            })
        });
        let Some(watcher) = watcher else {
            return false;
        };
        // SAFETY: the GIL is held and `dict` is a live dict.
        if unsafe { capi::PyDict_Watch(watcher, dict.as_ptr()) } < 0 {
            PyErr::take(py);
            return false;
        }
        true
    }
}
