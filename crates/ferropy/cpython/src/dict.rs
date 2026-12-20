//! Operations on values that ty types as `dict`. An exact `dict` takes the
//! C API's dict functions; any other object, such as a subclass that
//! overrides a method, takes the operation's generic path.

use pyo3::{
    Bound, PyAny, PyResult, intern,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _},
};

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
