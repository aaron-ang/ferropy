//! `CPython` layout access for inline or unavailable C API functions missing
//! from `pyo3-ffi`. Each accessor isolates one fact; `Py_3_*` cfgs from
//! `pyo3-build-config` select the interpreter layout. Use exported C API
//! functions through `PyO3` elsewhere.

#[cfg(all(Py_3_12, not(Py_GIL_DISABLED)))]
mod recursion;
#[cfg(all(Py_3_12, not(Py_GIL_DISABLED)))]
pub(crate) use recursion::PythonCall;

#[cfg(not(Py_3_14))]
use std::ffi::c_int;
#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
use std::ffi::{c_long, c_void};
#[cfg(not(Py_GIL_DISABLED))]
use std::ptr;
#[cfg(Py_3_13)]
use std::sync::atomic::AtomicUsize;

use pyo3::{Bound, PyAny, ffi};

#[cfg(all(Py_3_14, not(Py_GIL_DISABLED)))]
use crate::capi;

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

/// The frame data that the frame object `frame` holds, as words.
///
/// The caller must have checked that `frame` is a frame object.
#[cfg(not(Py_GIL_DISABLED))]
fn frame_data(frame: &Bound<'_, PyAny>) -> *mut *mut ffi::PyObject {
    // SAFETY: a frame object starts with `FrameObject`.
    unsafe { (&raw const (*frame.as_ptr().cast::<FrameObject>()).frame).read() }
}

/// Bind the local variable at `index` of the code of `frame` to `value`, or
/// unbind it. The free variables come last, after `co_nlocals` others,
/// where a cell stands for each.
///
/// The caller must have checked that `frame` is a frame object that
/// `PyFrame_New` made, whose code has a variable at `index`.
#[cfg(not(Py_GIL_DISABLED))]
pub(crate) fn bind_local(frame: &Bound<'_, PyAny>, index: usize, value: Option<Bound<'_, PyAny>>) {
    // From 3.14 a set lowest bit marks a slot that owns no reference: an
    // empty one, or one that holds an immortal object.
    #[cfg(Py_3_14)]
    let (word, owns) = (
        value.map_or(1, |value| {
            // SAFETY: the GIL is held and `value` is live.
            let immortal = unsafe { capi::PyUnstable_IsImmortal(value.as_ptr()) } != 0;
            value.into_ptr().expose_provenance() | usize::from(immortal)
        }),
        |word: usize| word & 1 == 0,
    );
    #[cfg(not(Py_3_14))]
    let (word, owns) = (
        value.map_or(0, |value| value.into_ptr().expose_provenance()),
        |word: usize| word != 0,
    );
    // SAFETY: the frame's slots follow its header, one for each of its
    // code's variables, and a slot's word is an owned reference if
    // `owns` says so.
    let old = unsafe {
        let slot = frame_data(frame).add(SLOTS + index).cast::<usize>();
        let old = slot.read();
        slot.write(word);
        old
    };
    if owns(old) {
        // SAFETY: the slot gave up its reference.
        unsafe { ffi::Py_DECREF(ptr::with_exposed_provenance_mut(old)) };
    }
}

/// Make `frame` hold its `slots` variables again if `frame.clear()` emptied
/// it, and return whether it had. Deallocation and the garbage collector
/// visit only what lies below the stack's top, which that resets.
///
/// The caller must have checked that `frame` is a frame object that
/// `PyFrame_New` made, whose code has `slots` variables, more than none.
#[cfg(not(Py_GIL_DISABLED))]
pub(crate) fn reopen(frame: &Bound<'_, PyAny>, slots: usize) -> bool {
    let data = frame_data(frame);
    // SAFETY: the stack's top follows the instruction pointer. Clearing a
    // frame leaves its slots empty, so the top may cover them again.
    unsafe {
        #[cfg(Py_3_14)]
        let (top, empty, full) = {
            let first = data.add(SLOTS);
            (
                data.add(TOP).cast::<*mut *mut ffi::PyObject>(),
                first,
                first.add(slots),
            )
        };
        #[cfg(not(Py_3_14))]
        let (top, empty, full) = (
            data.add(TOP).cast::<c_int>(),
            0,
            c_int::try_from(slots).expect("a function has fewer than 2^31 variables"),
        );
        let cleared = top.read() == empty;
        if cleared {
            top.write(full);
        }
        cleared
    }
}

/// Move `frame`, which is at the instruction `current` by its `f_lasti`, to
/// the one at `lasti`, which its `f_lasti` and `f_lineno` then report.
///
/// The caller must have checked that `frame` is a frame object that
/// `PyFrame_New` made, whose code has an instruction at `lasti`.
#[cfg(not(Py_GIL_DISABLED))]
pub(crate) fn set_lasti(frame: &Bound<'_, PyAny>, current: i32, lasti: i32) {
    // `f_lasti` is -1 one two-byte code unit before the first instruction.
    let current = if current < 0 { -2 } else { current };
    // SAFETY: the frame's data holds its instruction pointer after seven
    // other pointers.
    unsafe {
        let instruction = frame_data(frame).add(INSTRUCTION).cast::<*mut u8>();
        let moved = instruction
            .read()
            .wrapping_offset((lasti - current) as isize);
        instruction.write(moved);
    }
}

/// The frame object that `frame`, whose function has returned, records as
/// its caller's, or null.
///
/// The caller must have checked that `frame` is a frame object.
#[cfg(not(Py_GIL_DISABLED))]
pub(crate) fn back(frame: &Bound<'_, PyAny>) -> *mut ffi::PyObject {
    // SAFETY: a frame object starts with `FrameObject`.
    unsafe { (&raw const (*frame.as_ptr().cast::<FrameObject>()).back).read() }
}

/// Record the frame object `back` as the caller's of `frame`, whose
/// function has returned.
///
/// The caller must have checked that both are frame objects.
#[cfg(not(Py_GIL_DISABLED))]
pub(crate) fn set_back(frame: &Bound<'_, PyAny>, back: &Bound<'_, PyAny>) {
    // SAFETY: a frame object starts with `FrameObject` and owns `back`.
    unsafe {
        let field = &raw mut (*frame.as_ptr().cast::<FrameObject>()).back;
        let old = field.replace(back.clone().into_ptr());
        ffi::Py_XDECREF(old);
    }
}

/// A `PyFrameObject` up to `f_frame`, from `internal/pycore_frame.h`.
#[cfg(not(Py_GIL_DISABLED))]
#[repr(C)]
struct FrameObject {
    header: ffi::PyObject,
    back: *mut ffi::PyObject,
    frame: *mut *mut ffi::PyObject,
}

/// Where a `_PyInterpreterFrame`, from `internal/pycore_frame.h` or
/// `internal/pycore_interpframe_structs.h`, holds the current instruction,
/// `prev_instr` or `instr_ptr`, in words.
#[cfg(not(Py_GIL_DISABLED))]
const INSTRUCTION: usize = 7;
/// Where it holds the stack's top: from 3.14 a pointer, `stackpointer`, and
/// before an `int`, `stacktop`, that counts from `localsplus`.
#[cfg(not(Py_GIL_DISABLED))]
const TOP: usize = 8;
/// Where it holds `localsplus`, after flags that share the word of the
/// `int` before 3.14.
#[cfg(all(Py_3_14, not(Py_GIL_DISABLED)))]
const SLOTS: usize = 10;
#[cfg(not(any(Py_3_14, Py_GIL_DISABLED)))]
const SLOTS: usize = 9;

/// What the eval loop's breaker asks of the running thread at a backward
/// jump, as `_Py_HandlePending` reads it.
#[cfg(Py_3_12)]
#[derive(Clone, Copy)]
pub(crate) struct Breaker(usize);

#[cfg(Py_3_12)]
impl Breaker {
    /// Whether the breaker asks for anything. When it does not, no signal,
    /// GIL request or stop is pending, and the eval loop goes on.
    pub(crate) fn is_set(self) -> bool {
        self.0 != 0
    }

    #[cfg(Py_GIL_DISABLED)]
    pub(crate) fn stop_requested(self) -> bool {
        // _PY_EVAL_PLEASE_STOP_BIT in pycore_ceval.h.
        self.0 & (1 << 5) != 0
    }
}

// Request bits below the instrumentation version in pycore_ceval.h;
// 3.15 adds _PY_EVAL_PROCESS_DELAYED_BIT at bit 8.
#[cfg(all(Py_3_13, not(Py_3_15)))]
const EVENTS: usize = (1 << 8) - 1;
#[cfg(Py_3_15)]
const EVENTS: usize = (1 << 9) - 1;
#[cfg(all(Py_3_13, not(Py_GIL_DISABLED)))]
const GIL_DROP_REQUEST: usize = 1 << 0;

/// Read the running thread's eval breaker: the request bits of the
/// thread's `eval_breaker` from 3.13, below the instrumentation version
/// that shares the word, and the interpreter's `ceval.eval_breaker` in
/// 3.12.
#[cfg(Py_3_12)]
#[inline]
pub(crate) fn breaker() -> Breaker {
    use std::sync::atomic::Ordering;
    #[cfg(Py_3_13)]
    {
        // SAFETY: the running thread is attached, so its state is live, and
        // other threads set `eval_breaker` atomically.
        let word = unsafe { thread_breaker() }.load(Ordering::Relaxed);
        Breaker(word & EVENTS)
    }
    #[cfg(not(Py_3_13))]
    {
        use std::sync::atomic::AtomicI32;
        // SAFETY: the running thread holds the GIL, so its interpreter is
        // live, and other threads set the breaker atomically.
        let set = unsafe {
            let interpreter = ffi::PyInterpreterState_Get().cast::<Interpreter>();
            AtomicI32::from_ptr(&raw mut (*interpreter).ceval.eval_breaker).load(Ordering::Relaxed)
        };
        Breaker(usize::from(set != 0))
    }
}

/// Whether another thread has asked the running thread, which holds the
/// GIL, to drop it: bit 0 of the breaker from 3.13, and the interpreter's
/// `ceval.gil_drop_request` in 3.12.
#[cfg(all(Py_3_12, not(Py_GIL_DISABLED)))]
#[inline]
pub(crate) fn gil_drop_requested(breaker: Breaker) -> bool {
    #[cfg(Py_3_13)]
    {
        breaker.0 & GIL_DROP_REQUEST != 0
    }
    #[cfg(not(Py_3_13))]
    {
        use std::sync::atomic::{AtomicI32, Ordering};
        let _ = breaker;
        // SAFETY: as in `breaker`.
        unsafe {
            let interpreter = ffi::PyInterpreterState_Get().cast::<Interpreter>();
            AtomicI32::from_ptr(&raw mut (*interpreter).ceval.gil_drop_request)
                .load(Ordering::Relaxed)
                != 0
        }
    }
}

/// The running thread's `eval_breaker`.
///
/// The caller must be attached.
#[cfg(Py_3_13)]
unsafe fn thread_breaker() -> &'static AtomicUsize {
    // SAFETY: the caller is attached, so its state is live for as long as
    // it runs, and the word is only accessed atomically.
    unsafe {
        let state = ffi::PyThreadState_Get().cast::<ThreadState>();
        AtomicUsize::from_ptr(&raw mut (*state).eval_breaker)
    }
}

/// A `PyThreadState` up to `eval_breaker`, from `cpython/pystate.h`, the
/// same on free-threaded builds.
#[cfg(Py_3_13)]
#[repr(C)]
struct ThreadState {
    prev: *mut ThreadState,
    next: *mut ThreadState,
    interp: *mut ffi::PyInterpreterState,
    eval_breaker: usize,
}

/// A 3.12 `PyInterpreterState` up to `ceval.gil_drop_request`, from
/// `internal/pycore_interp.h`, which places these fields first for tools
/// that read them from outside the process.
#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
#[repr(C)]
struct Interpreter {
    next: *mut Interpreter,
    id: i64,
    id_refcount: i64,
    requires_idref: c_int,
    id_mutex: *mut c_void,
    initialized: c_int,
    finalizing: c_int,
    monitoring_version: u64,
    last_restart_version: u64,
    threads: Threads,
    runtime: *mut c_void,
    finalizing_state: usize,
    gc: Gc,
    sysdict: *mut ffi::PyObject,
    builtins: *mut ffi::PyObject,
    ceval: Ceval,
}

#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
#[repr(C)]
struct Threads {
    next_unique_id: u64,
    head: *mut ffi::PyThreadState,
    count: c_long,
    stacksize: usize,
}

#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
#[repr(C)]
struct Gc {
    trash_delete_later: *mut ffi::PyObject,
    trash_delete_nesting: c_int,
    enabled: c_int,
    debug: c_int,
    generations: [Generation; 3],
    generation0: *mut c_void,
    permanent_generation: Generation,
    generation_stats: [[isize; 3]; 3],
    collecting: c_int,
    garbage: *mut ffi::PyObject,
    callbacks: *mut ffi::PyObject,
    long_lived_total: isize,
    long_lived_pending: isize,
}

#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
#[repr(C)]
struct Generation {
    head: [usize; 2],
    threshold: c_int,
    count: c_int,
}

/// The start of `struct _ceval_state`.
#[cfg(all(Py_3_12, not(Py_3_13), not(Py_GIL_DISABLED)))]
#[repr(C)]
struct Ceval {
    eval_breaker: c_int,
    gil_drop_request: c_int,
}

/// Clear `code`'s version, so that no function `MAKE_FUNCTION` creates from
/// it from now on has a version, and calls of those functions never
/// specialize. `MAKE_FUNCTION` copies the code's version into the function
/// after the function watcher ran, and a function's version is what
/// specialized calls check instead of its vectorcall. `CPython` gives code
/// no version too once its version counter runs out.
///
/// The caller must hold the GIL and pass a code object.
#[cfg(all(Py_3_12, not(Py_3_14)))]
pub(crate) fn clear_code_version(code: &Bound<'_, PyAny>) {
    let code = code.as_ptr().cast::<Code>();
    // SAFETY: a code object starts with `Code`, and the GIL serializes
    // writes to its version, which only `MAKE_FUNCTION` and this read.
    unsafe { (&raw mut (*code).version).write(0) };
}

/// The start of `PyCodeObject`, the same on 3.12 and 3.13.
#[cfg(all(Py_3_12, not(Py_3_14)))]
#[repr(C)]
struct Code {
    header: ffi::PyVarObject,
    consts: *mut ffi::PyObject,
    names: *mut ffi::PyObject,
    exception_table: *mut ffi::PyObject,
    flags: c_int,
    // `co_argcount` through `co_nfreevars`.
    counts: [c_int; 10],
    version: u32,
}
