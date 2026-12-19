//! Run a native body for a vectorcall of the function it belongs to.

use std::ptr;

use pyo3::{
    Borrowed, Bound, PyAny, PyResult, Python, ffi,
    types::{PyDict, PyTuple, PyTupleMethods},
};

use crate::{functions, guard};

/// The namespaces of the function that a native body runs for: the module
/// dict its code reads globals from, and the builtins it captured when
/// Python created it.
pub struct Frame<'py> {
    /// The function's `__globals__`.
    pub globals: Bound<'py, PyDict>,
    /// The function's builtins.
    pub builtins: Bound<'py, PyDict>,
}

/// Run `body` for a vectorcall of `func` with `params` positional
/// parameters, and return its result as the vectorcall does: a new
/// reference, or null with the exception set.
///
/// A call with exactly the positional arguments the parameters take, after
/// filling missing ones from `__defaults__`, runs `body`. Any other call,
/// such as one with keyword arguments or too many arguments, runs the
/// function's source, which binds the arguments or raises `CPython`'s own
/// `TypeError`. So does a call of a function whose globals or builtins are
/// not exact dicts. The call counts as a recursive call of C code, so
/// runaway native recursion raises `RecursionError` instead of overflowing
/// the stack. That check is `CPython`'s C recursion limit before 3.14 and
/// its stack check after, not `sys.getrecursionlimit()`, so the depth at
/// which native recursion raises differs from Python's. A panic in `body`
/// stops the process, as [`guard`] describes.
///
/// # Safety
///
/// The arguments must be those of a vectorcall of `func`, a function, with
/// the GIL held.
pub unsafe fn call(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
    params: usize,
    body: impl for<'py> FnOnce(
        Python<'py>,
        &Frame<'py>,
        &[Bound<'py, PyAny>],
    ) -> PyResult<Bound<'py, PyAny>>,
) -> *mut ffi::PyObject {
    // Attaching, where the GIL is held already, counts the attachment, so
    // PyO3 drops each object the body releases at once rather than when
    // the thread next attaches.
    let attached = |py: Python<'_>| {
        // SAFETY: the caller passes a vectorcall's arguments.
        let given = unsafe { ffi::PyVectorcall_NARGS(nargsf) };
        let given = usize::try_from(given).unwrap_or(usize::MAX);
        // SAFETY: `kwnames` is null or a tuple, as in any vectorcall.
        let keywords = !kwnames.is_null() && unsafe { ffi::PyTuple_GET_SIZE(kwnames) } != 0;
        // SAFETY: `func` is a live function.
        let function = unsafe { &*func.cast::<ffi::PyFunctionObject>() };
        let missing = params.saturating_sub(given);
        // SAFETY: the function owns its defaults, a tuple or null.
        let defaults = unsafe { Bound::from_borrowed_ptr_or_opt(py, function.func_defaults) };
        let defaults = defaults.and_then(|defaults| defaults.cast_into::<PyTuple>().ok());
        let available = defaults.as_ref().map_or(0, PyTupleMethods::len);
        // `LOAD_GLOBAL` reads exact dicts directly and anything else, such
        // as a dict subclass with `__missing__` or a non-dict `__builtins__`,
        // through the mapping protocol, which the source runs.
        // SAFETY: the function owns its globals and builtins.
        let exact = unsafe {
            ffi::PyDict_CheckExact(function.func_globals) != 0
                && ffi::PyDict_CheckExact(function.func_builtins) != 0
        };
        if keywords || given > params || missing > available || !exact {
            // SAFETY: as the caller promises.
            return unsafe { functions::call_source(func, args, nargsf, kwnames) };
        }
        let mut arguments = Vec::with_capacity(params);
        for index in 0..given {
            // SAFETY: a vectorcall passes `given` live arguments.
            let arg = unsafe { Borrowed::from_ptr(py, *args.add(index)) };
            arguments.push(arg.to_owned());
        }
        if let Some(defaults) = &defaults {
            for index in available - missing..available {
                arguments.push(
                    defaults
                        .get_item(index)
                        .unwrap_or_else(|_| py.None().into_bound(py)),
                );
            }
        }
        // SAFETY: the function owns its globals and builtins, which are
        // exact dicts, as checked above.
        let frame = unsafe {
            Frame {
                globals: Bound::from_borrowed_ptr(py, function.func_globals).cast_into_unchecked(),
                builtins: Bound::from_borrowed_ptr(py, function.func_builtins)
                    .cast_into_unchecked(),
            }
        };
        // SAFETY: the GIL is held; the message is NUL-terminated.
        if unsafe { ffi::Py_EnterRecursiveCall(c"".as_ptr()) } != 0 {
            return ptr::null_mut();
        }
        let result = body(py, &frame, &arguments);
        // SAFETY: matches the call above.
        unsafe { ffi::Py_LeaveRecursiveCall() };
        match result {
            Ok(result) => result.into_ptr(),
            Err(err) => {
                err.restore(py);
                ptr::null_mut()
            }
        }
    };
    // SAFETY: the caller holds the GIL, so the interpreter is initialized
    // and the thread can attach.
    guard(|| unsafe { Python::attach_unchecked(attached) })
}
