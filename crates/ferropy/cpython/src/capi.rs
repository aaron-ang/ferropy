//! The C API functions that pyo3-ffi does not bind. On Windows, they link
//! the DLL that `python_dll` names through `raw-dylib`, as pyo3-ffi does.

#[cfg(Py_3_12)]
use std::ffi::c_int;

use pyo3::ffi;

/// `PyDict_WatchCallback`.
#[cfg(Py_3_12)]
pub(crate) type DictCallback = unsafe extern "C" fn(
    event: c_int,
    dict: *mut ffi::PyObject,
    key: *mut ffi::PyObject,
    value: *mut ffi::PyObject,
) -> c_int;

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

// The DLLs must match the list in `build.rs`.
libpython! {
    "python311", "python311_d", "python312", "python312_d", "python313", "python313_d",
    "python314", "python314_d", "python314t", "python314t_d", "python315", "python315_d",
    "python315t", "python315t_d";
    unsafe extern "C" {
        #[cfg(feature = "extension")]
        pub(crate) fn PyMethod_New(func: *mut ffi::PyObject, instance: *mut ffi::PyObject) -> *mut ffi::PyObject;
        #[cfg(Py_3_12)]
        pub(crate) fn PyDict_AddWatcher(callback: DictCallback) -> c_int;
        #[cfg(Py_3_12)]
        pub(crate) fn PyDict_Watch(watcher: c_int, dict: *mut ffi::PyObject) -> c_int;
        #[cfg(Py_3_12)]
        pub(crate) fn PyFunction_AddWatcher(callback: FunctionCallback) -> c_int;
        #[cfg(Py_3_12)]
        pub(crate) fn PyFunction_SetVectorcall(func: *mut ffi::PyObject, vectorcall: ffi::vectorcallfunc);
    }
}
