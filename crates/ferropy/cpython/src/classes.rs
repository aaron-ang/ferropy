//! Keep class calls on native `__init__` entries on `CPython` 3.13+.
//! `CALL_ALLOC_AND_ENTER_INIT` bypasses vectorcall when `__new__` is
//! `object.__new__`, `__init__` is a Python function, and `tp_alloc` is
//! `PyType_GenericAlloc`. A forwarding allocator prevents that specialization
//! without changing allocation, copying, or pickling. Set it on every entry
//! call, including source calls, to invalidate earlier specializations.

use std::ptr;

use pyo3::ffi;

/// Give the class of the first positional argument of a call of a native
/// `__init__`, its instance, an allocator that the specializer does not
/// inline, if it allocates with `PyType_GenericAlloc`. A class defined by a
/// `class` statement does, and so does each of its subclasses, which this
/// reaches on their first call of the `__init__`. Static and immutable
/// types keep their slots, and a call without positional arguments changes
/// nothing.
///
/// # Safety
///
/// The caller must be a vectorcall entry, attached to the interpreter, and
/// pass the `args` and `nargsf` it was called with.
pub unsafe fn reach_init(args: *const *mut ffi::PyObject, nargsf: usize) {
    // SAFETY: as the caller promises, a first argument is a live object,
    // whose type lives at least as long. Only a mutable heap type's slot
    // changes, as assigning one of its attributes would change its slots.
    unsafe {
        if ffi::PyVectorcall_NARGS(nargsf) == 0 {
            return;
        }
        let ty = ffi::Py_TYPE(*args);
        // `object`'s slot holds `PyType_GenericAlloc` at the address the
        // interpreter itself uses, where an imported function's address may
        // be a stub's.
        let generic = (*ptr::addr_of!(ffi::PyBaseObject_Type)).tp_alloc;
        if (*ty).tp_alloc.map(|alloc| alloc as usize) != generic.map(|alloc| alloc as usize) {
            return;
        }
        let flags = ffi::PyType_GetFlags(ty);
        if flags & ffi::Py_TPFLAGS_HEAPTYPE == 0 || flags & ffi::Py_TPFLAGS_IMMUTABLETYPE != 0 {
            return;
        }
        (*ty).tp_alloc = Some(allocate);
        ffi::PyType_Modified(ty);
    }
}

// `PyType_GenericAlloc`, under another address.
unsafe extern "C" fn allocate(
    ty: *mut ffi::PyTypeObject,
    items: ffi::Py_ssize_t,
) -> *mut ffi::PyObject {
    // SAFETY: CPython calls the slot as it calls `PyType_GenericAlloc`.
    unsafe { ffi::PyType_GenericAlloc(ty, items) }
}
