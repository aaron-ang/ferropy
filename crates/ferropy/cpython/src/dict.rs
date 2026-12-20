//! Operations on values that ty types as `dict`. An exact `dict` takes the
//! C API's dict functions; any other object, such as a subclass that
//! overrides a method or defines `__missing__`, takes the operation's
//! generic path.

use pyo3::{
    Bound, PyAny, PyErr, PyResult, PyTypeInfo as _,
    exceptions::PyKeyError,
    ffi, intern,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _, PyTuple},
};

use crate::{Int, globals};

/// `d.get`, loaded before its arguments are evaluated, as `CPython` loads
/// a method before it evaluates the call's arguments.
pub enum Get<'py> {
    /// An exact `dict`, whose `get` is `dict.get`.
    Dict(Bound<'py, PyDict>),
    /// The attribute of any other object.
    Attribute(Bound<'py, PyAny>),
}

impl<'py> Get<'py> {
    /// `d.get` without the call.
    ///
    /// # Errors
    ///
    /// Returns the error that loading the attribute of an object other than
    /// an exact `dict` raises.
    #[inline]
    pub fn load(d: Bound<'py, PyAny>) -> PyResult<Self> {
        match d.cast_into_exact::<PyDict>() {
            Ok(dict) => Ok(Self::Dict(dict)),
            Err(other) => {
                let d = other.into_inner();
                let py = d.py();
                d.getattr(intern!(py, "get")).map(Self::Attribute)
            }
        }
    }

    /// The call of the loaded method with `key`, and `default` if the call
    /// passes one.
    ///
    /// # Errors
    ///
    /// Returns the error that the call raises, such as `TypeError` for an
    /// unhashable key.
    #[inline]
    pub fn call(
        &self,
        key: Bound<'py, PyAny>,
        default: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        match self {
            Self::Dict(dict) => Ok(match dict.get_item(key)? {
                Some(value) => value,
                None => default.unwrap_or_else(|| dict.py().None().into_bound(dict.py())),
            }),
            Self::Attribute(method) => match default {
                Some(default) => method.call1((key, default)),
                None => method.call1((key,)),
            },
        }
    }
}

/// `d[key]`.
///
/// # Errors
///
/// Returns the error that `CPython`'s subscript raises, such as
/// `KeyError(key)` for a missing key.
#[inline]
pub fn get_item<'py>(
    d: &Bound<'py, PyAny>,
    key: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    match d.cast_exact::<PyDict>() {
        Ok(dict) => dict.get_item(key)?.ok_or_else(|| key_error(key)),
        Err(_) => d.get_item(key),
    }
}

/// `d[key] = value`.
///
/// # Errors
///
/// Returns the error that `CPython`'s store raises, such as `TypeError`
/// for an unhashable key.
#[inline]
pub fn set_item<'py>(
    d: &Bound<'py, PyAny>,
    key: Bound<'py, PyAny>,
    value: Bound<'py, PyAny>,
) -> PyResult<()> {
    match d.cast_exact::<PyDict>() {
        Ok(dict) => dict.set_item(key, value),
        Err(_) => d.set_item(key, value),
    }
}

/// `len(d)`, where `len` is the value code loads for the name `len`.
///
/// # Errors
///
/// Returns the error that calling a `len` other than the builtin raises.
#[inline]
pub fn len<'py>(len: &Bound<'py, PyAny>, d: Bound<'py, PyAny>) -> PyResult<Int<'py>> {
    if let Ok(dict) = d.cast_exact::<PyDict>()
        && globals::is_len(len)
        && let Ok(len) = i64::try_from(dict.len())
    {
        return Ok(Int::from(len));
    }
    len.call1((d,)).map(Int::from)
}

// `_PyErr_SetKeyError`: `KeyError(key)`, even when `key` is a tuple, which
// `PyErr_SetObject` would take as the arguments. `PyErr_SetObject` also
// sets `__context__` from the handled exception.
#[cold]
fn key_error(key: &Bound<'_, PyAny>) -> PyErr {
    let py = key.py();
    match PyTuple::new(py, [key]) {
        // SAFETY: the GIL is held and both arguments are live references.
        Ok(args) => unsafe {
            ffi::PyErr_SetObject(PyKeyError::type_object_raw(py).cast(), args.as_ptr());
            PyErr::fetch(py)
        },
        Err(err) => err,
    }
}
