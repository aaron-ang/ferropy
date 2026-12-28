//! `raise` and `except` as `CPython`'s eval loop runs them, so the raised
//! exception, its `__cause__` and `__context__`, and `sys.exception()`
//! match.
//!
//! Native code holds an exception as a [`PyErr`] in a `PyResult` and raises
//! only through [`raise`] and [`raise_from`], which set `__context__` when
//! the exception is raised, as `CPython` does. `PyO3`'s lazy errors set it
//! only when restored.

use std::{marker::PhantomData, ptr};

use pyo3::{
    Bound, PyAny, PyErr, PyResult, PyTypeInfo, Python,
    exceptions::{PyBaseException, PyNameError, PyRuntimeError, PyTypeError, PyUnboundLocalError},
    ffi,
    types::{PyAnyMethods as _, PyString, PyTuple, PyTupleMethods as _},
};

/// The error that `raise exc` raises.
///
/// # Errors
///
/// Returns the error that making the exception raises instead.
pub fn raise(py: Python<'_>, exc: &Bound<'_, PyAny>) -> PyResult<PyErr> {
    let (class, value) = instance(py, exc)?;
    Ok(set(py, &class, &value))
}

/// The error that `raise exc from cause` raises.
///
/// # Errors
///
/// Returns the error that making the exception or its cause raises instead.
pub fn raise_from(
    py: Python<'_>,
    exc: &Bound<'_, PyAny>,
    cause: &Bound<'_, PyAny>,
) -> PyResult<PyErr> {
    let (class, value) = instance(py, exc)?;
    let cause = if cause.is_none() {
        None
    } else if is_exception_class(cause) {
        // 3.11 and 3.12 take whatever the class returns as the cause.
        Some(if cfg!(Py_3_13) {
            instance(py, cause)?.1
        } else {
            cause.call0()?
        })
    } else if is_exception(cause) {
        Some(cause.clone())
    } else {
        let message = "exception causes must derive from BaseException";
        return Err(type_error(py, message));
    };
    // `PyException_SetCause` steals the cause and also sets
    // `__suppress_context__`. `PyErr::set_cause` takes only exceptions.
    // SAFETY: the GIL is held and `value` is an exception instance.
    unsafe {
        ffi::PyException_SetCause(
            value.as_ptr(),
            cause.map_or(ptr::null_mut(), Bound::into_ptr),
        );
    }
    Ok(set(py, &class, &value))
}

/// A bare `raise`, which raises the handled exception again unchanged.
#[must_use]
pub fn reraise(py: Python<'_>) -> PyErr {
    // SAFETY: the GIL is held. The call returns a new reference or null.
    let handled = unsafe { Bound::from_owned_ptr_or_opt(py, ffi::PyErr_GetHandledException()) };
    match handled {
        Some(exc) if !exc.is_none() => PyErr::from_value(exc),
        _ => {
            let message = PyString::new(py, "No active exception to reraise");
            // SAFETY: the GIL is held and both arguments are live references.
            unsafe {
                ffi::PyErr_SetObject(PyRuntimeError::type_object_raw(py).cast(), message.as_ptr());
            }
            PyErr::fetch(py)
        }
    }
}

/// The `UnboundLocalError` that reading the local `name` raises before
/// anything binds it.
#[must_use]
pub fn unbound_local(py: Python<'_>, name: &str) -> PyErr {
    let message =
        format!("cannot access local variable '{name}' where it is not associated with a value");
    let message = PyString::new(py, &message);
    // SAFETY: the GIL is held and both arguments are live references.
    unsafe {
        ffi::PyErr_SetObject(
            PyUnboundLocalError::type_object_raw(py).cast(),
            message.as_ptr(),
        );
    }
    PyErr::fetch(py)
}

/// The `NameError` that reading the free variable `name` raises while its
/// cell is empty, with the name in `name`, as `LOAD_DEREF` raises it.
#[must_use]
pub fn unbound_free(py: Python<'_>, name: &str) -> PyErr {
    let message = format!(
        "cannot access free variable '{name}' where it is not associated with a value in \
         enclosing scope"
    );
    let exc = (|| {
        let exc = py.get_type::<PyNameError>().call1((message,))?;
        exc.setattr("name", name)?;
        raise(py, &exc)
    })();
    exc.unwrap_or_else(|err| err)
}

/// `err` with its exception created, if `PyO3` had deferred that, as
/// though raised now. Creating it sets its `__context__` from the handled
/// exception, so native code calls this before the handled exception
/// changes: as an exception leaves a `try` block, an `except` clause or a
/// `finally` block.
#[must_use]
pub fn normalize(py: Python<'_>, err: PyErr) -> PyErr {
    // Restoring a deferred error raises it with `PyErr_SetObject`. Unlike
    // `PyErr::value`, this never releases the GIL.
    err.restore(py);
    PyErr::fetch(py)
}

/// Whether `err` matches the class or tuple of classes of an `except`
/// clause, as `CHECK_EXC_MATCH` decides. Call it while `err` is handled.
///
/// # Errors
///
/// Raises `TypeError` if a class does not derive from `BaseException`.
pub fn matches(py: Python<'_>, err: &PyErr, class: &Bound<'_, PyAny>) -> PyResult<bool> {
    catchable(class)?;
    Ok(err.is_instance(py, class))
}

/// Check that `class`, a class or a tuple of classes, can be caught.
pub(crate) fn catchable(class: &Bound<'_, PyAny>) -> PyResult<()> {
    let valid = match class.cast::<PyTuple>() {
        Ok(classes) => classes.iter().all(|class| is_exception_class(&class)),
        Err(_) => is_exception_class(class),
    };
    if valid {
        return Ok(());
    }
    Err(type_error(
        class.py(),
        "catching classes that do not inherit from BaseException is not allowed",
    ))
}

/// Run `body` while `err` is the handled exception, as `CPython` does from
/// the start of an `except` clause, before it matches the class, to its
/// end, and through a `finally` block that an exception entered.
/// `sys.exception()` then returns it, and exceptions raised in `body` take
/// it as their `__context__`.
///
/// Restoring writes the previous handled exception into the current
/// exception-state item. In a generator frame that handles nothing, that
/// stores an outer frame's exception in the generator's item, where
/// `CPython` leaves none.
///
/// # Errors
///
/// Returns `body`'s error.
pub fn handling<T>(py: Python<'_>, err: &PyErr, body: impl FnOnce() -> PyResult<T>) -> PyResult<T> {
    let _handled = Handled::enter(py, err);
    body()
}

/// The exception that is the handled one until this drops, which restores
/// the previous one even in a panic.
pub(crate) struct Handled<'py> {
    previous: *mut ffi::PyObject,
    _gil: PhantomData<Python<'py>>,
}

impl<'py> Handled<'py> {
    pub(crate) fn enter(py: Python<'py>, err: &PyErr) -> Self {
        // SAFETY: the GIL is held. `PyErr_GetHandledException` returns a new
        // reference or null, and `PyErr_SetHandledException` takes its own.
        unsafe {
            let previous = ffi::PyErr_GetHandledException();
            ffi::PyErr_SetHandledException(err.value(py).as_ptr());
            Self {
                previous,
                _gil: PhantomData,
            }
        }
    }
}

impl Drop for Handled<'_> {
    fn drop(&mut self) {
        // SAFETY: `'py` keeps the GIL held. `PyErr_SetHandledException`
        // takes its own reference, so release the one that this owns.
        unsafe {
            ffi::PyErr_SetHandledException(self.previous);
            ffi::Py_XDECREF(self.previous);
        }
    }
}

// `do_raise` in `ceval.c`: call a class with no arguments and check that
// the result is an exception. Return the class to raise and the value.
fn instance<'py>(
    py: Python<'py>,
    exc: &Bound<'py, PyAny>,
) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
    if is_exception_class(exc) {
        let value = exc.call0()?;
        if is_exception(&value) {
            return Ok((exc.clone(), value));
        }
        let message = format!(
            "calling {} should have returned an instance of BaseException, not {}",
            exc.repr()?,
            value.get_type().repr()?
        );
        Err(type_error(py, &message))
    } else if is_exception(exc) {
        Ok((exc.get_type().into_any(), exc.clone()))
    } else {
        Err(type_error(py, "exceptions must derive from BaseException"))
    }
}

// `PyExceptionClass_Check`, which reads type flags and runs no Python code.
fn is_exception_class(object: &Bound<'_, PyAny>) -> bool {
    // SAFETY: the GIL is held and `object` is a live reference.
    unsafe { ffi::PyExceptionClass_Check(object.as_ptr()) != 0 }
}

fn is_exception(object: &Bound<'_, PyAny>) -> bool {
    object.is_instance_of::<PyBaseException>()
}

// `_PyErr_SetObject` sets `__context__` from the handled exception and
// breaks cycles; `PyErr_SetObject` is its public form. It calls `class`
// with `value` when `value` is not an instance of `class`.
fn set(py: Python<'_>, class: &Bound<'_, PyAny>, value: &Bound<'_, PyAny>) -> PyErr {
    // SAFETY: the GIL is held, `class` is an exception class and `value` an
    // exception instance.
    unsafe {
        ffi::PyErr_SetObject(class.as_ptr(), value.as_ptr());
    }
    PyErr::fetch(py)
}

fn type_error(py: Python<'_>, message: &str) -> PyErr {
    new::<PyTypeError>(py, message)
}

/// The error that raising the exception class `E` with `message` gives, as
/// `_PyErr_SetString`, which also sets `__context__`, raises it.
pub(crate) fn new<E: PyTypeInfo>(py: Python<'_>, message: &str) -> PyErr {
    let message = PyString::new(py, message);
    // SAFETY: the GIL is held and both arguments are live references.
    unsafe {
        ffi::PyErr_SetObject(E::type_object_raw(py).cast(), message.as_ptr());
    }
    PyErr::fetch(py)
}
