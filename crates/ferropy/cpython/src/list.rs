//! Operations on values that ty types as `list`. An exact `list` takes the
//! C API's list functions; any other object, such as a subclass that
//! overrides a method, takes the operation's generic path.

use pyo3::{
    Bound, PyAny, PyResult, intern,
    types::{PyAnyMethods as _, PyList, PyListMethods as _},
};

/// `xs.append`, loaded before its argument is evaluated, as `CPython`
/// loads a method before it evaluates the call's arguments.
pub enum Append<'py> {
    /// An exact `list`, whose `append` is `list.append`.
    List(Bound<'py, PyList>),
    /// The attribute of any other object.
    Attribute(Bound<'py, PyAny>),
}

impl<'py> Append<'py> {
    /// `xs.append` without the call.
    ///
    /// # Errors
    ///
    /// Returns the error that loading the attribute of an object other than
    /// an exact `list` raises.
    #[inline]
    pub fn load(xs: Bound<'py, PyAny>) -> PyResult<Self> {
        match xs.cast_into_exact::<PyList>() {
            Ok(list) => Ok(Self::List(list)),
            Err(other) => {
                let xs = other.into_inner();
                let py = xs.py();
                xs.getattr(intern!(py, "append")).map(Self::Attribute)
            }
        }
    }

    /// The call of the loaded method with `item`.
    ///
    /// # Errors
    ///
    /// Returns the error that the call raises.
    #[inline]
    pub fn call(&self, item: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        match self {
            Self::List(list) => {
                list.append(item)?;
                Ok(list.py().None().into_bound(list.py()))
            }
            Self::Attribute(method) => method.call1((item,)),
        }
    }
}
