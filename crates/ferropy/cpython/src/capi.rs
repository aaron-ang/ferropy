//! The C API items that pyo3-ffi does not bind. On Windows, they link
//! the DLL that `python_dll` names through `raw-dylib`, as pyo3-ffi does.

#[cfg(Py_3_12)]
use std::ffi::c_int;

use pyo3::ffi;

/// `PyFunction_WatchCallback`.
#[cfg(Py_3_12)]
pub(crate) type FunctionCallback = unsafe extern "C" fn(
    event: c_int,
    func: *mut ffi::PyObject,
    value: *mut ffi::PyObject,
) -> c_int;

// `PyFunction_WatchEvent`'s values.
#[cfg(Py_3_12)]
pub(crate) const FUNCTION_CREATE: c_int = 0;
#[cfg(Py_3_12)]
pub(crate) const FUNCTION_MODIFY_CODE: c_int = 2;
#[cfg(Py_3_12)]
pub(crate) const FUNCTION_MODIFY_DEFAULTS: c_int = 3;
#[cfg(Py_3_12)]
pub(crate) const FUNCTION_MODIFY_KWDEFAULTS: c_int = 4;

macro_rules! libpython {
    ($($dll:literal),*; $block:item) => {
        $(
            #[cfg_attr(
                all(python_dll = $dll, target_arch = "x86"),
                link(name = $dll, kind = "raw-dylib", import_name_type = "undecorated")
            )]
            #[cfg_attr(
                all(python_dll = $dll, not(target_arch = "x86")),
                link(name = $dll, kind = "raw-dylib")
            )]
        )*
        $block
    };
}

include!("dlls.rs");

python_dlls! {
    libpython
    unsafe extern "C" {
        #[cfg(Py_3_15)]
        pub(crate) static mut PyLazyImport_Type: ffi::PyTypeObject;
        #[cfg(feature = "extension")]
        pub(crate) fn PyMethod_New(func: *mut ffi::PyObject, instance: *mut ffi::PyObject) -> *mut ffi::PyObject;
        #[cfg(all(Py_3_14, not(Py_GIL_DISABLED)))]
        pub(crate) fn PyUnstable_IsImmortal(object: *mut ffi::PyObject) -> c_int;
        #[cfg(Py_3_12)]
        pub(crate) fn PyFunction_AddWatcher(callback: FunctionCallback) -> c_int;
        #[cfg(Py_3_12)]
        pub(crate) fn PyFunction_SetVectorcall(func: *mut ffi::PyObject, vectorcall: ffi::vectorcallfunc);
        #[cfg(Py_3_12)]
        pub(crate) fn PyUnstable_Exc_PrepReraiseStar(orig: *mut ffi::PyObject, excs: *mut ffi::PyObject) -> *mut ffi::PyObject;
    }
}
