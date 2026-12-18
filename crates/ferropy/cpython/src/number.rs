//! Number protocol calls as `BINARY_OP` makes them, including the in-place
//! operators that `PyO3` does not wrap.

use pyo3::{Bound, PyAny, PyResult, ffi, types::PyAnyMethods as _};

/// A binary operation on objects.
pub(crate) type Binary<'py> =
    fn(&Bound<'py, PyAny>, &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>>;

/// A comparison of objects as a condition.
pub(crate) type Compare<'py> = fn(&Bound<'py, PyAny>, &Bound<'py, PyAny>) -> PyResult<bool>;

/// `x ** y`, as `BINARY_OP` calls `PyNumber_Power` with `None`.
///
/// # Errors
///
/// Returns the error that the call raises.
pub fn pow<'py>(x: &Bound<'py, PyAny>, y: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    x.pow(y, x.py().None())
}

macro_rules! inplace {
    ($($name:ident: $function:path;)*) => {$(
        #[doc = concat!("The in-place operator that `", stringify!($function), "` runs.")]
        ///
        /// # Errors
        ///
        /// Returns the error that the call raises.
        pub fn $name<'py>(
            x: &Bound<'py, PyAny>,
            y: &Bound<'py, PyAny>,
        ) -> PyResult<Bound<'py, PyAny>> {
            // SAFETY: both pointers are live references and the GIL is held.
            unsafe { Bound::from_owned_ptr_or_err(x.py(), $function(x.as_ptr(), y.as_ptr())) }
        }
    )*};
}

inplace! {
    inplace_add: ffi::PyNumber_InPlaceAdd;
    inplace_sub: ffi::PyNumber_InPlaceSubtract;
    inplace_mul: ffi::PyNumber_InPlaceMultiply;
    inplace_true_div: ffi::PyNumber_InPlaceTrueDivide;
    inplace_floor_div: ffi::PyNumber_InPlaceFloorDivide;
    inplace_rem: ffi::PyNumber_InPlaceRemainder;
    inplace_lshift: ffi::PyNumber_InPlaceLshift;
    inplace_rshift: ffi::PyNumber_InPlaceRshift;
    inplace_and: ffi::PyNumber_InPlaceAnd;
    inplace_or: ffi::PyNumber_InPlaceOr;
    inplace_xor: ffi::PyNumber_InPlaceXor;
}

/// `x **= y`, as `BINARY_OP` calls `PyNumber_InPlacePower` with `None`.
///
/// # Errors
///
/// Returns the error that the call raises.
pub fn inplace_pow<'py>(
    x: &Bound<'py, PyAny>,
    y: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    // SAFETY: all pointers are live references and the GIL is held.
    unsafe {
        Bound::from_owned_ptr_or_err(
            x.py(),
            ffi::PyNumber_InPlacePower(x.as_ptr(), y.as_ptr(), ffi::Py_None()),
        )
    }
}
