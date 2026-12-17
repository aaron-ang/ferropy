//! The C API functions that pyo3-ffi does not bind. On Windows, they link
//! the DLL that `python_dll` names through `raw-dylib`, as pyo3-ffi does.

use std::ffi::c_int;

use pyo3::ffi;

/// `PyDict_WatchCallback`.
pub(crate) type DictCallback = unsafe extern "C" fn(
    event: c_int,
    dict: *mut ffi::PyObject,
    key: *mut ffi::PyObject,
    value: *mut ffi::PyObject,
) -> c_int;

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
    "python314", "python314_d", "python315", "python315_d";
    unsafe extern "C" {
        pub(crate) fn PyDict_AddWatcher(callback: DictCallback) -> c_int;
        pub(crate) fn PyDict_Watch(watcher: c_int, dict: *mut ffi::PyObject) -> c_int;
    }
}
