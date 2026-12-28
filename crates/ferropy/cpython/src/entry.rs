//! Run a native body for a vectorcall of the function it belongs to.

use std::{
    cell::{Cell, OnceCell},
    ptr,
};

use pyo3::{
    Borrowed, Bound, PyAny, PyErr, PyResult, Python, ffi,
    types::{
        PyAnyMethods as _, PyDict, PyDictMethods as _, PyString, PyStringMethods as _, PyTuple,
        PyTupleMethods,
    },
};

#[cfg(Py_GIL_DISABLED)]
use crate::eval;
#[cfg(all(Py_3_12, not(Py_GIL_DISABLED)))]
use crate::layout::PythonCall;
use crate::{
    errors, functions, guard,
    traceback::{self, Site},
};

/// The function's globals, captured builtins, and traceback positions.
pub struct Frame<'py> {
    /// The function's `__globals__`.
    pub globals: Bound<'py, PyDict>,
    /// The function's builtins.
    pub builtins: Bound<'py, PyDict>,
    pub(crate) code: Bound<'py, PyAny>,
    pub(crate) closure: Option<Bound<'py, PyTuple>>,
    // The arguments the parameters bound, in the order of `code`'s
    // variable names.
    pub(crate) arguments: Vec<Bound<'py, PyAny>>,
    sites: &'static [Site],
    pub(crate) object: OnceCell<Object<'py>>,
    constants: OnceCell<Bound<'py, PyTuple>>,
}

/// The frame object that tracebacks hold.
pub(crate) struct Object<'py> {
    pub(crate) frame: Bound<'py, PyAny>,
    /// Whether it holds the function's variables, as a new one does.
    pub(crate) bound: Cell<bool>,
    /// The names of the function's variables, but for its free variables,
    /// in the order of the frame's slots.
    #[cfg(not(Py_GIL_DISABLED))]
    pub(crate) names: Option<Bound<'py, PyTuple>>,
}

impl<'py> Frame<'py> {
    /// `result`, with a traceback entry for site `site` added to its error,
    /// as `CPython` adds one for the instruction that raised as the
    /// exception leaves it. An error that only passes through the
    /// operation, as from a closure that runs a block, already has its
    /// entry and gets no other.
    ///
    /// # Errors
    ///
    /// Returns `result`'s error with the entry.
    #[inline]
    pub fn at<T>(&self, result: PyResult<T>, site: usize) -> PyResult<T> {
        result.map_err(|err| self.failed(err, site))
    }

    /// The object the function's code loads at `site`, when it loads a constant.
    ///
    /// # Errors
    ///
    /// Returns an error if the code's constants cannot be read.
    #[inline]
    pub fn constant(&self, site: usize) -> PyResult<Option<Bound<'py, PyAny>>> {
        let Some(index) = self.sites[site].index else {
            return Ok(None);
        };
        let constants = if let Some(constants) = self.constants.get() {
            constants
        } else {
            let constants = self
                .code
                .getattr(pyo3::intern!(self.code.py(), "co_consts"))?
                .cast_into::<PyTuple>()?;
            self.constants.get_or_init(|| constants)
        };
        constants.get_item(index).map(Some)
    }

    /// The value of the free variable `name`, which the operation at `site`
    /// reads from the function's closure as `LOAD_DEREF` does.
    ///
    /// # Errors
    ///
    /// Returns `CPython`'s `NameError` if the cell is empty.
    ///
    /// # Panics
    ///
    /// Panics if the site names no cell of the closure, which only code
    /// without that free variable has.
    pub fn free(&self, site: usize, name: &str) -> PyResult<Bound<'py, PyAny>> {
        let py = self.globals.py();
        // The emitter reads a free variable only of code whose closure holds
        // it, and `FunctionType` gives such code a closure of cells.
        let cell = self
            .closure
            .as_ref()
            .zip(self.sites[site].index)
            .and_then(|(closure, index)| closure.get_item(index).ok())
            .expect("the closure holds the free variable's cell");
        // SAFETY: the GIL is held, and `cell` is a live cell. The call
        // returns a new reference, or null with no exception set.
        let value = unsafe { ffi::PyCell_Get(cell.as_ptr()) };
        if value.is_null() {
            return Err(errors::unbound_free(py, name));
        }
        // SAFETY: a new reference.
        Ok(unsafe { Bound::from_owned_ptr(py, value) })
    }

    /// `err` with a traceback entry for site `site` added, as for
    /// [`Frame::at`], for an error that the body raises itself.
    #[cold]
    #[inline(never)]
    #[must_use]
    pub fn place(&self, err: PyErr, site: usize) -> PyErr {
        traceback::add(self.globals.py(), err, self, self.sites[site], false)
    }

    /// The error that `raised` holds, which a `raise` statement at site
    /// `site` raises, or that making its exception did, with its traceback
    /// entry.
    #[must_use]
    pub fn raise(&self, raised: PyResult<PyErr>, site: usize) -> PyErr {
        match raised {
            Ok(err) => self.place(err, site),
            Err(err) => self.failed(err, site),
        }
    }

    #[cold]
    #[inline(never)]
    fn failed(&self, err: PyErr, site: usize) -> PyErr {
        traceback::add(self.globals.py(), err, self, self.sites[site], true)
    }

    /// Whether anything but this holds the function's frame, whose variables
    /// [`Frame::save`] then stores.
    #[inline]
    #[must_use]
    pub fn traced(&self) -> bool {
        self.object
            .get()
            // SAFETY: the GIL is held and `object` is a live reference.
            .is_some_and(|object| unsafe { ffi::Py_REFCNT(object.frame.as_ptr()) } > 1)
    }

    /// Store the values of the function's variables in the frame that
    /// tracebacks hold, or their absence where they are unbound. `locals`
    /// names each by an interned string.
    #[cold]
    #[inline(never)]
    pub fn save<const N: usize>(
        &self,
        locals: [(&Bound<'py, PyString>, Option<Bound<'py, PyAny>>); N],
    ) {
        traceback::save(self, locals);
    }

    /// Whether the frame that tracebacks hold keeps the values of the
    /// function's variables alive.
    #[inline]
    #[must_use]
    pub fn bound(&self) -> bool {
        self.object.get().is_some_and(|object| object.bound.get())
    }

    /// Unbind the variables in the frame that tracebacks hold, so that it
    /// does not keep their values alive as the function goes on.
    #[inline]
    pub fn release(&self) {
        if self.bound() {
            traceback::release(self);
        }
    }
}

/// The parameters of a function whose body runs natively, as its code
/// lists them.
pub struct Signature {
    /// How many parameters take positional arguments: `co_argcount`.
    pub positional: usize,
    /// How many of those take only positional arguments:
    /// `co_posonlyargcount`.
    pub posonly: usize,
    /// Every parameter's name, the positional ones first, then the
    /// keyword-only ones.
    pub names: &'static [&'static str],
}

/// Run `body` for a vectorcall of `func`, whose parameters `signature`
/// lists, and return its result as the vectorcall does: a new reference, or
/// null with the exception set.
///
/// The arguments bind as `CPython` binds them: positional arguments in
/// order, keyword arguments by name, then each missing parameter from
/// `__defaults__` or `__kwdefaults__`. `body` gets them in the order of
/// `signature`'s names. A call that does not bind, such as one with too
/// many arguments, an unknown keyword or a missing argument, runs the
/// function's source instead, which raises `CPython`'s own `TypeError`. So
/// does a call of a function whose globals or builtins are not exact dicts.
/// So does a call that would look up a default in a `__kwdefaults__` with a
/// key that is not exactly a `str`, whose `__eq__` the lookup may run.
/// Free-threaded interpreters before 3.14.11 or 3.15.3 run every call from source.
/// The call counts as a recursive call of C code, so runaway native
/// recursion raises `RecursionError` instead of overflowing the stack. That
/// check is `CPython`'s C recursion limit before 3.14 and its stack check
/// after. Native bodies also consume Python's recursion budget on GIL
/// builds, so source and native calls share the configured limit. The C
/// stack guard can stop native recursion earlier. A panic in `body` stops
/// the process, as [`guard`] describes.
///
/// `sites` places each of `body`'s operations in the function's code, for
/// [`Frame::at`].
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
    signature: &Signature,
    sites: &'static [Site],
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
        #[cfg(Py_GIL_DISABLED)]
        if !eval::can_suspend() {
            // SAFETY: this entry received the function's vectorcall arguments.
            return unsafe { functions::call_source(func, args, nargsf, kwnames) };
        }
        // `func` is a live function. Binding may run Python code that
        // changes its fields, so they are read through the pointer.
        let function = func.cast::<ffi::PyFunctionObject>();
        // SAFETY: a function's globals and builtins never change.
        let (globals, builtins) = unsafe { ((*function).func_globals, (*function).func_builtins) };
        // The call runs the code the function has when called, even if
        // binding assigns `__code__`, as in `CPython`.
        // SAFETY: the function owns its code.
        let code = unsafe { Bound::from_borrowed_ptr(py, (*function).func_code) };
        // `LOAD_GLOBAL` reads exact dicts directly and anything else, such
        // as a dict subclass with `__missing__` or a non-dict `__builtins__`,
        // through the mapping protocol, which the source runs.
        // SAFETY: the function owns its globals and builtins.
        let exact = unsafe {
            ffi::PyDict_CheckExact(globals) != 0 && ffi::PyDict_CheckExact(builtins) != 0
        };
        let arguments = if exact {
            // SAFETY: the caller passes a vectorcall's arguments.
            match unsafe { bind(py, function, args, nargsf, kwnames, signature) } {
                Ok(arguments) => arguments,
                Err(err) => {
                    err.restore(py);
                    return ptr::null_mut();
                }
            }
        } else {
            None
        };
        let Some(arguments) = arguments else {
            // SAFETY: as the caller promises.
            return unsafe { functions::call_source(func, args, nargsf, kwnames) };
        };
        // SAFETY: the function owns its globals and builtins, which are
        // exact dicts, as checked above, and its closure, which is null or
        // a tuple and never changes.
        let frame = unsafe {
            let closure = (*function).func_closure;
            Frame {
                globals: Bound::from_borrowed_ptr(py, globals).cast_into_unchecked(),
                builtins: Bound::from_borrowed_ptr(py, builtins).cast_into_unchecked(),
                code,
                closure: (!closure.is_null())
                    .then(|| Bound::from_borrowed_ptr(py, closure).cast_into_unchecked()),
                arguments,
                sites,
                object: OnceCell::new(),
                constants: OnceCell::new(),
            }
        };
        // SAFETY: the GIL is held; the message is NUL-terminated.
        if unsafe { ffi::Py_EnterRecursiveCall(c"".as_ptr()) } != 0 {
            // Native frames still need the C stack guard, but expose Python's
            // recursive-function error instead of its C stack-usage diagnostic.
            // SAFETY: the GIL is held and both exception objects are builtins.
            unsafe {
                if ffi::PyErr_ExceptionMatches(ffi::PyExc_RecursionError) != 0 {
                    ffi::PyErr_SetString(
                        ffi::PyExc_RecursionError,
                        c"maximum recursion depth exceeded".as_ptr(),
                    );
                }
            }
            return ptr::null_mut();
        }
        #[cfg(all(Py_3_12, not(Py_GIL_DISABLED)))]
        let result =
            PythonCall::enter(py).and_then(|_recursion| body(py, &frame, &frame.arguments));
        #[cfg(not(all(Py_3_12, not(Py_GIL_DISABLED))))]
        let result = body(py, &frame, &frame.arguments);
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

// Return None when binding needs the source's TypeError or can run Python code.
unsafe fn bind<'py>(
    py: Python<'py>,
    function: *mut ffi::PyFunctionObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
    signature: &Signature,
) -> PyResult<Option<Vec<Bound<'py, PyAny>>>> {
    // SAFETY: the caller passes a vectorcall's arguments.
    let Ok(given) = usize::try_from(unsafe { ffi::PyVectorcall_NARGS(nargsf) }) else {
        return Ok(None);
    };
    if given > signature.positional {
        return Ok(None);
    }
    let mut slots: Vec<Option<Bound<'py, PyAny>>> = vec![None; signature.names.len()];
    for (index, slot) in slots.iter_mut().enumerate().take(given) {
        // SAFETY: a vectorcall passes `given` live positional arguments.
        *slot = Some(unsafe { Borrowed::from_ptr(py, *args.add(index)) }.to_owned());
    }
    if !kwnames.is_null() {
        // SAFETY: `kwnames` is a tuple of the keywords' names, whose values
        // follow the positional arguments.
        let kwnames = unsafe { Borrowed::from_ptr(py, kwnames).cast_unchecked::<PyTuple>() };
        for (offset, name) in kwnames.iter().enumerate() {
            // CPython compares other names with `__eq__`, which may run code.
            let Ok(name) = name.cast_exact::<PyString>() else {
                return Ok(None);
            };
            let Ok(name) = name.to_str() else {
                return Ok(None);
            };
            let Some(position) = signature.names[signature.posonly..]
                .iter()
                .position(|param| *param == name)
            else {
                return Ok(None);
            };
            let slot = &mut slots[signature.posonly + position];
            if slot.is_some() {
                return Ok(None);
            }
            // SAFETY: as above.
            *slot = Some(unsafe { Borrowed::from_ptr(py, *args.add(given + offset)) }.to_owned());
        }
    }
    // SAFETY: the function owns its defaults, a tuple or null.
    let defaults = unsafe { Bound::from_borrowed_ptr_or_opt(py, (*function).func_defaults) }
        .and_then(|defaults| defaults.cast_into::<PyTuple>().ok());
    let available = defaults.as_ref().map_or(0, PyTupleMethods::len);
    let mut scanned: Option<Bound<'py, PyDict>> = None;
    let mut arguments = Vec::with_capacity(slots.len());
    for (index, slot) in slots.into_iter().enumerate() {
        let value = match slot {
            Some(value) => Some(value),
            None if index < signature.positional => defaults.as_ref().and_then(|defaults| {
                let default = (index + available).checked_sub(signature.positional)?;
                defaults.get_item(default).ok()
            }),
            // `CPython` reads `__kwdefaults__` again for each parameter,
            // since the `__eq__` of a key may replace it. Each dict read
            // is scanned once.
            None => {
                // SAFETY: the function owns its keyword defaults, a dict or
                // null.
                let Some(kwdefaults) =
                    unsafe { Bound::from_borrowed_ptr_or_opt(py, (*function).func_kwdefaults) }
                        .and_then(|kwdefaults| kwdefaults.cast_into::<PyDict>().ok())
                else {
                    return Ok(None);
                };
                if !scanned
                    .as_ref()
                    .is_some_and(|scanned| scanned.is(&kwdefaults))
                {
                    // A lookup compares a key that is not a string with
                    // its `__eq__`, which the source runs.
                    if !kwdefaults.is_empty()
                        && kwdefaults
                            .iter()
                            .any(|(key, _)| !key.is_exact_instance_of::<PyString>())
                    {
                        return Ok(None);
                    }
                    scanned = Some(kwdefaults.clone());
                }
                kwdefaults.get_item(signature.names[index])?
            }
        };
        let Some(value) = value else {
            return Ok(None);
        };
        arguments.push(value);
    }
    Ok(Some(arguments))
}
