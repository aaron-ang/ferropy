//! Operations on values that ty types as `list`. An exact `list` takes the
//! C API's list functions; any other object, such as a subclass that
//! overrides a method, takes the operation's generic path.

use pyo3::{
    Bound, PyAny, PyResult, intern,
    types::{PyAnyMethods as _, PyList, PyListMethods as _},
};

use crate::{Int, globals};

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

/// `xs[index]` for an `index` that ty types as `int`.
///
/// # Errors
///
/// Returns the error that `CPython`'s subscript raises, such as
/// `IndexError` for an index out of range.
#[inline]
pub fn get_item<'py>(xs: &Bound<'py, PyAny>, index: &Int<'py>) -> PyResult<Bound<'py, PyAny>> {
    if let Ok(list) = xs.cast_exact::<PyList>()
        && let Some(index) = index.fast()
    {
        let len = list.len();
        // A negative index counts from the end. Out of range, the generic
        // path raises `CPython`'s error.
        let index = if index < 0 {
            isize::try_from(index)
                .ok()
                .and_then(|index| len.checked_add_signed(index))
        } else {
            usize::try_from(index).ok()
        };
        if let Some(index) = index.filter(|&index| index < len) {
            return list.get_item(index);
        }
    }
    xs.get_item(index.to_object(xs.py()))
}

/// `len(xs)`, where `len` is the value code loads for the name `len`.
///
/// # Errors
///
/// Returns the error that calling a `len` other than the builtin raises.
#[inline]
pub fn len<'py>(len: &Bound<'py, PyAny>, xs: Bound<'py, PyAny>) -> PyResult<Int<'py>> {
    if let Ok(list) = xs.cast_exact::<PyList>()
        && globals::is_len(len)
        && let Ok(len) = i64::try_from(list.len())
    {
        return Ok(Int::from(len));
    }
    len.call1((xs,)).map(Int::from)
}
