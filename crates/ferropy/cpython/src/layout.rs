//! Reads of `CPython` object layouts that the C API exposes only as inline
//! functions, which `pyo3-ffi` does not bind for every release.
//!
//! Each fact is one function, and the `Py_3_*` cfgs that `pyo3-build-config`
//! derives from the interpreter select its release's layout. Everything
//! else calls exported functions through `PyO3`.

use pyo3::{Bound, PyAny, ffi};

/// The value of an exact `int` with at most one digit, as
/// `PyUnstable_Long_CompactValue` reads it, or `None` for a wider value.
///
/// The caller must have checked that `int` is an exact `int`.
#[inline]
pub(crate) fn compact_int(int: &Bound<'_, PyAny>) -> Option<i64> {
    let long = int.as_ptr().cast::<Long>();
    // SAFETY: an exact int is a `PyLongObject`, which always allocates at
    // least one digit after its header. Only these fields are read, as the
    // header's reference count can change under a shared reference.
    unsafe {
        #[cfg(Py_3_12)]
        {
            // `lv_tag` holds the digit count above three flag bits, and its
            // low two bits encode the sign as 1 - sign.
            let tag = (&raw const (*long).tag).read();
            if tag >= 2 << 3 {
                return None;
            }
            let digit = (&raw const (*long).digit).read();
            #[expect(clippy::cast_possible_wrap, reason = "the sign tag is 0, 1 or 2")]
            Some((1 - (tag & 3) as i64) * i64::from(digit))
        }
        #[cfg(not(Py_3_12))]
        {
            // `ob_size` is the signed digit count.
            let size = (&raw const (*long).header.ob_size).read();
            if !(-1..=1).contains(&size) {
                return None;
            }
            let digit = (&raw const (*long).digit).read();
            Some(i64::try_from(size).unwrap_or_default() * i64::from(digit))
        }
    }
}

/// A `PyLongObject` up to its first 30-bit digit.
#[cfg(Py_3_12)]
#[repr(C)]
struct Long {
    header: ffi::PyObject,
    // `_PyLongValue`.
    tag: usize,
    digit: u32,
}

/// A `PyLongObject` up to its first 30-bit digit.
#[cfg(not(Py_3_12))]
#[repr(C)]
struct Long {
    header: ffi::PyVarObject,
    digit: u32,
}
