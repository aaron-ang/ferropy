//! The extension module `fixture._native`, written against the C API as C
//! extension modules are.

use std::ptr;

use pyo3_ffi::{
    METH_FASTCALL, Py_DecRef, Py_ssize_t, PyErr_Occurred, PyErr_SetString, PyExc_TypeError,
    PyImport_ImportModule, PyLong_AsLongLong, PyLong_FromLongLong, PyMethodDef, PyMethodDefPointer,
    PyModule_Create, PyModuleDef, PyModuleDef_HEAD_INIT, PyObject,
};

unsafe extern "C" {
    fn fixture_helper_add(a: i64, b: i64) -> i64;
}

#[cfg(feature = "unexported")]
unsafe extern "C" {
    fn PyFixture_Unexported() -> *mut PyObject;
}

// `add(a, b)`, which the helper library computes.
unsafe extern "C" fn add(
    _: *mut PyObject,
    args: *mut *mut PyObject,
    count: Py_ssize_t,
) -> *mut PyObject {
    unsafe {
        if count != 2 {
            PyErr_SetString(PyExc_TypeError, c"add() takes 2 arguments".as_ptr());
            return ptr::null_mut();
        }
        let a = PyLong_AsLongLong(*args);
        let b = PyLong_AsLongLong(*args.add(1));
        if !PyErr_Occurred().is_null() {
            return ptr::null_mut();
        }
        PyLong_FromLongLong(fixture_helper_add(a, b))
    }
}

static mut METHODS: [PyMethodDef; 2] = [
    PyMethodDef {
        ml_name: c"add".as_ptr(),
        ml_meth: PyMethodDefPointer {
            PyCFunctionFast: add,
        },
        ml_flags: METH_FASTCALL,
        ml_doc: ptr::null(),
    },
    PyMethodDef::zeroed(),
];

static mut MODULE: PyModuleDef = PyModuleDef {
    m_base: PyModuleDef_HEAD_INIT,
    m_name: c"fixture._native".as_ptr(),
    m_doc: ptr::null(),
    m_size: -1,
    m_methods: ptr::null_mut(),
    m_slots: ptr::null_mut(),
    m_traverse: None,
    m_clear: None,
    m_free: None,
};

/// Create the module, once it imports `fixture._hooks`.
///
/// # Safety
///
/// `CPython` calls this once, holding the GIL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PyInit__native() -> *mut PyObject {
    unsafe {
        #[cfg(feature = "unexported")]
        if std::hint::black_box(false) {
            return PyFixture_Unexported();
        }
        let hooks = PyImport_ImportModule(c"fixture._hooks".as_ptr());
        if hooks.is_null() {
            return ptr::null_mut();
        }
        Py_DecRef(hooks);
        MODULE.m_methods = (&raw mut METHODS).cast();
        let module = PyModule_Create(&raw mut MODULE);
        // Free-threaded CPython would otherwise enable the GIL and warn.
        #[cfg(Py_GIL_DISABLED)]
        if !module.is_null()
            && pyo3_ffi::PyUnstable_Module_SetGIL(module, pyo3_ffi::Py_MOD_GIL_NOT_USED) < 0
        {
            Py_DecRef(module);
            return ptr::null_mut();
        }
        module
    }
}
