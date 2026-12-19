//! Attach native bodies to the function objects that Python creates from
//! their source.
//!
//! The module's source defines every function, so each is a real
//! `function`, with its own `__code__`, `__defaults__` and `repr`. On 3.12
//! and later, a function watcher gives each new function whose code matches
//! a native body that body's vectorcall entry, so calls from Python run it.
//! Replacing the function's code or defaults restores the source's
//! vectorcall, since the native body follows the source it came from. 3.11
//! has no function watchers, so calls from Python run the source there.
//!
//! On 3.12 and 3.13, `MAKE_FUNCTION` sets the function's version after the
//! watcher runs, and specialized calls check only that version, so they run
//! the source. Code that runs a definition natively therefore attaches the
//! entry again with [`attach_to`] once the definition finishes.
//!
//! Only a new function, which no other thread can see yet, ever gains an
//! entry on 3.14 and later. A function's code or defaults change after the
//! watcher hears of it, outside the stop-the-world that swaps them, so on a
//! free-threaded build an entry attached to a function that other threads
//! already see could outlive the code it follows.

use pyo3::{Bound, PyAny, PyResult, Python, ffi};

/// A function whose body runs natively, found by where its code starts.
pub struct Function {
    /// The code's `co_filename`.
    pub filename: &'static str,
    /// The code's `co_qualname`.
    pub qualname: &'static str,
    /// The code's `co_firstlineno`.
    pub line: u32,
    /// The code's `co_argcount`, which the entry takes.
    pub args: u32,
    /// The source of the definition, which starts on line `line`. Only a
    /// definition in a module's body runs natively, so the source starts at
    /// the line's first column. Only code equal to what this compiles to
    /// gains the entry.
    pub source: &'static str,
    /// The vectorcall entry that runs the body.
    pub entry: ffi::vectorcallfunc,
}

/// From now on, give each function that Python creates from the code of one
/// of `functions` that function's entry.
///
/// Returns whether calls from Python reach the entries: not on 3.11, nor
/// when every function watcher slot is taken. Only the first call attaches;
/// later calls return its result.
#[must_use]
pub fn attach(py: Python<'_>, functions: &'static [Function]) -> bool {
    #[cfg(Py_3_12)]
    return watcher::attach(py, functions);
    #[cfg(not(Py_3_12))]
    {
        let _ = (py, functions);
        false
    }
}

/// Give `func` its entry if its code has a native body, after the statement
/// that created it finished.
///
/// Only 3.12 and 3.13 need this, and they have no free-threaded build. On
/// 3.14 and later the watcher already attached the entry when Python created
/// the function, and this does nothing: another thread may hold the function
/// by now and replace its code between the check and the swap.
///
/// # Errors
///
/// Returns the error that reading the function's code raises.
pub fn attach_to(func: &Bound<'_, PyAny>) -> PyResult<()> {
    #[cfg(all(Py_3_12, not(Py_3_14)))]
    return watcher::create(func);
    #[cfg(any(not(Py_3_12), Py_3_14))]
    {
        let _ = func;
        Ok(())
    }
}

/// Call `func` as its source runs, for an entry that does not take a call,
/// such as one with keyword arguments.
///
/// # Safety
///
/// The arguments must be those of a vectorcall of `func`, a function, with
/// the GIL held.
pub unsafe fn call_source(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    #[cfg(Py_3_12)]
    if let Some(source) = watcher::source() {
        // SAFETY: the caller passes a vectorcall of a function, which the
        // source's vectorcall takes.
        return unsafe { source(func, args, nargsf, kwnames) };
    }
    // Without a saved vectorcall, no function has an entry, so its own
    // vectorcall runs the source.
    // SAFETY: as above.
    unsafe { ffi::PyObject_Vectorcall(func, args, nargsf, kwnames) }
}

#[cfg(Py_3_12)]
mod watcher {
    use std::{
        collections::HashMap,
        ffi::c_int,
        ptr,
        sync::{Mutex, MutexGuard, OnceLock, PoisonError},
    };

    use pyo3::{
        Bound, Py, PyAny, PyErr, PyResult, PyTypeInfo as _, Python,
        exceptions::PyRuntimeError,
        ffi,
        panic::PanicException,
        sync::PyOnceLock,
        types::{PyAnyMethods as _, PyCode, PyFunction, PyStringMethods as _},
    };

    use super::Function;
    use crate::{capi, guard};

    // The functions by first line, which is cheap to read and rules out
    // almost every other function. `None` when no watcher slot was free.
    type Table = HashMap<u32, Vec<&'static Function>>;
    static TABLE: PyOnceLock<Option<Table>> = PyOnceLock::new();
    // The vectorcall that every function starts with.
    static SOURCE: OnceLock<ffi::vectorcallfunc> = OnceLock::new();
    // The code each function's definition compiles to, by the function's
    // address, with the future flags it compiled with, or `None` if
    // compiling it failed.
    type References = HashMap<usize, (c_int, Option<Py<PyAny>>)>;
    static REFERENCES: OnceLock<Mutex<References>> = OnceLock::new();

    pub(super) fn attach(py: Python<'_>, functions: &'static [Function]) -> bool {
        // PyO3 creates this type when it first takes an error. In native
        // code at the recursion limit, creating it fails, and taking that
        // error waits on the creation itself, so create it now.
        PanicException::type_object(py);
        TABLE
            .get_or_init(py, || {
                // SAFETY: the GIL is held.
                if unsafe { capi::PyFunction_AddWatcher(watch) } < 0 {
                    PyErr::take(py);
                    return None;
                }
                let mut table = Table::new();
                for function in functions {
                    table.entry(function.line).or_default().push(function);
                }
                Some(table)
            })
            .is_some()
    }

    fn table(py: Python<'_>) -> Option<&'static Table> {
        TABLE.get(py)?.as_ref()
    }

    pub(super) fn source() -> Option<ffi::vectorcallfunc> {
        SOURCE.get().copied()
    }

    unsafe extern "C" fn watch(
        event: c_int,
        func: *mut ffi::PyObject,
        _: *mut ffi::PyObject,
    ) -> c_int {
        guard(|| {
            // SAFETY: CPython calls watchers with the GIL held, and passes a
            // live function.
            let (py, func) = unsafe {
                let py = Python::assume_attached();
                (py, Bound::from_borrowed_ptr(py, func))
            };
            let restores = match event {
                capi::FUNCTION_CREATE => false,
                capi::FUNCTION_MODIFY_CODE
                | capi::FUNCTION_MODIFY_DEFAULTS
                | capi::FUNCTION_MODIFY_KWDEFAULTS => true,
                _ => return 0,
            };
            // An exception may be pending, and must stay as it was. The raw
            // call keeps it untouched, where `PyErr::take` would resume a
            // pending `PanicException`.
            // SAFETY: the GIL is held.
            let pending = unsafe { ffi::PyErr_GetRaisedException() };
            let result = if restores {
                restore(&func);
                Ok(())
            } else {
                create(&func)
            };
            match (result, pending.is_null()) {
                (Ok(()), _) => {
                    // SAFETY: the GIL is held, and this gives back the
                    // reference taken above. Null leaves no exception set,
                    // as on entry.
                    unsafe { ffi::PyErr_SetRaisedException(pending) };
                    0
                }
                // CPython reports the error as unraisable.
                (Err(err), true) => {
                    err.restore(py);
                    -1
                }
                (Err(err), false) => {
                    err.write_unraisable(py, Some(&func));
                    // SAFETY: as above.
                    unsafe { ffi::PyErr_SetRaisedException(pending) };
                    0
                }
            }
        })
    }

    pub(super) fn create(func: &Bound<'_, PyAny>) -> PyResult<()> {
        let Some(table) = table(func.py()) else {
            return Ok(());
        };
        if !func.is_exact_instance_of::<PyFunction>() {
            return Ok(());
        }
        let code = func.getattr("__code__")?;
        let line: u32 = code.getattr("co_firstlineno")?.extract()?;
        let Some(candidates) = table.get(&line) else {
            return Ok(());
        };
        let filename = code.getattr("co_filename")?;
        let qualname = code.getattr("co_qualname")?;
        let (filename, qualname) = (filename.str()?, qualname.str()?);
        // A name with lone surrogates has no UTF-8 form and matches nothing.
        let (Ok(filename), Ok(qualname)) = (filename.to_str(), qualname.to_str()) else {
            return Ok(());
        };
        let args: u32 = code.getattr("co_argcount")?.extract()?;
        let Some(function) = candidates.iter().find(|function| {
            function.filename == filename && function.qualname == qualname && function.args == args
        }) else {
            return Ok(());
        };
        // Other code can share the name, place and arguments, as code that
        // `exec` compiles from edited source does, so the code must also be
        // what the definition compiles to.
        let Some(reference) = reference(function, &code)? else {
            return Ok(());
        };
        if !code.eq(reference)? {
            return Ok(());
        }
        // SAFETY: the GIL is held and `func` is a live function.
        unsafe {
            // `call_source` needs the source's vectorcall, so a function
            // without one keeps it.
            let Some(source) = ffi::PyVectorcall_Function(func.as_ptr()) else {
                return Ok(());
            };
            SOURCE.get_or_init(|| source);
            capi::PyFunction_SetVectorcall(func.as_ptr(), function.entry);
        }
        Ok(())
    }

    // The code that `function`'s definition compiles to with the future
    // flags of `code`, which a module's future imports set on all its code.
    // Code objects compare by everything but their filename, which matched
    // already. Each function keeps its result until code with other flags
    // asks, so a reloaded module compiles nothing again. A failure, which
    // would be a bug in ferropy, is returned once and leaves the function's
    // later code to its source.
    fn reference<'py>(
        function: &'static Function,
        code: &Bound<'py, PyAny>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        let py = code.py();
        let flags = code.getattr("co_flags")?.extract::<c_int>()? & future(py)?;
        let key = ptr::from_ref(function) as usize;
        if let Some((cached, reference)) = lock().get(&key)
            && *cached == flags
        {
            return Ok(reference
                .as_ref()
                .map(|reference| reference.bind(py).clone()));
        }
        let result = compile(function, flags, py);
        let kept = result
            .as_ref()
            .ok()
            .map(|reference| reference.clone().unbind());
        // Drop any replaced reference after the lock is released, since
        // dropping it can run Python code.
        let replaced = lock().insert(key, (flags, kept));
        drop(replaced);
        result.map(Some)
    }

    fn compile<'py>(
        function: &Function,
        flags: c_int,
        py: Python<'py>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let builtins = py.import("builtins")?;
        // Blank lines put the definition on its own line, as `define` does.
        let text = "\n".repeat(function.line.saturating_sub(1) as usize) + function.source;
        let module =
            builtins
                .getattr("compile")?
                .call1((text, function.filename, "exec", flags, true))?;
        let mut found = None;
        for constant in module.getattr("co_consts")?.try_iter()? {
            let constant = constant?;
            if constant.is_instance_of::<PyCode>()
                && constant.getattr("co_qualname")?.eq(function.qualname)?
            {
                found = Some(constant);
            }
        }
        found.ok_or_else(|| {
            PyRuntimeError::new_err("internal error: a native function's source defines no code")
        })
    }

    // The flags of every `__future__` feature. Python 3 ignores most of the
    // features, but code that `compile` made with one of their flags
    // carries it in `co_flags`, so the reference compiles with the same
    // ones. The flag of `nested_scopes` is `CO_NESTED`, which `compile`
    // ignores, so code that carries it, which no module's own definition
    // does, never equals the reference.
    fn future(py: Python<'_>) -> PyResult<c_int> {
        static FLAGS: PyOnceLock<c_int> = PyOnceLock::new();
        FLAGS
            .get_or_try_init(py, || {
                let future = py.import("__future__")?;
                let mut flags = 0;
                for feature in future.getattr("all_feature_names")?.try_iter()? {
                    flags |= future
                        .getattr(feature?.str()?)?
                        .getattr("compiler_flag")?
                        .extract::<c_int>()?;
                }
                Ok(flags)
            })
            .copied()
    }

    // The lock is never held while Python code runs.
    fn lock() -> MutexGuard<'static, References> {
        REFERENCES
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn restore(func: &Bound<'_, PyAny>) {
        let (Some(table), Some(&source)) = (table(func.py()), SOURCE.get()) else {
            return;
        };
        // SAFETY: the GIL is held and `func` is a live function.
        let current = unsafe { ffi::PyVectorcall_Function(func.as_ptr()) };
        let attached = current.is_some_and(|current| {
            table
                .values()
                .flatten()
                .any(|function| function.entry as usize == current as usize)
        });
        if attached {
            // SAFETY: as above.
            unsafe { capi::PyFunction_SetVectorcall(func.as_ptr(), source) };
        }
    }
}
