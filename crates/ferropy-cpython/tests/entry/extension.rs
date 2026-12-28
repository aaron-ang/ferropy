use std::{
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};

use indoc::indoc;
#[cfg(all(windows, not(Py_3_12)))]
use pyo3::exceptions::PyRecursionError;
use pyo3::{
    Bound, PyAny, Python,
    exceptions::PyImportError,
    ffi,
    types::{
        PyAnyMethods as _, PyBool, PyDict, PyDictMethods as _, PyList, PyListMethods as _, PyTuple,
    },
};

use ferropy_cpython::{entry, eval, extension};

use crate::support;

static SIGNATURE: entry::Signature = entry::Signature {
    positional: 2,
    posonly: 1,
    names: &["x", "y", "z"],
};

unsafe extern "C" fn native(
    function: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargs: usize,
    names: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    // SAFETY: the facade forwards the original function's vectorcall.
    unsafe {
        entry::call(
            function,
            args,
            nargs,
            names,
            &SIGNATURE,
            &[],
            |py, _, args| PyTuple::new(py, args).map(Bound::into_any),
        )
    }
}

fn reference(function: &Bound<'_, PyAny>) -> Vec<u8> {
    function
        .py()
        .import("marshal")
        .unwrap()
        .call_method1("dumps", (function.getattr("__code__").unwrap(),))
        .unwrap()
        .extract()
        .unwrap()
}

#[test]
fn native_callables_keep_function_metadata_and_binding() {
    support::python(|py| {
        let globals = PyDict::new(py);
        support::run(
            py,
            &globals,
            indoc! {r#"
            import inspect

            def f(x, /, y=3, *, z=4):
                """original documentation"""
                return "source"

            original = f
            result = None
        "#},
        );
        let function = globals.get_item("f").unwrap().unwrap();
        let reference = reference(&function);
        // SAFETY: this interpreter marshaled the code and native matches its signature.
        let wrapped = unsafe { extension::wrap(&function, &reference, native) }.unwrap();
        globals.set_item("f", wrapped).unwrap();
        support::run(
            py,
            &globals,
            indoc! {r#"
            assert f(1) == (1, 3, 4)
            assert f(1, z=8) == (1, 3, 8)
            assert f.__wrapped__ is original
            assert f.__code__ is original.__code__
            assert f.__dict__ is original.__dict__
            assert f.__doc__ == "original documentation"
            assert f.__module__ == original.__module__
            assert inspect.signature(f) == inspect.signature(original)
            f.__defaults__ = (10,)
            f.__kwdefaults__ = {"z": 20}
            assert f(1) == (1, 10, 20)
            f.__name__ = "renamed"
            f.__doc__ = "changed documentation"
            f.extra = 42
            assert f.__name__ == original.__name__ == "renamed"
            assert f.__doc__ == "changed documentation"
            assert original.extra == 42
            del f.extra
            assert not hasattr(original, "extra")
            try:
                f(x=1)
            except TypeError as error:
                assert "positional-only" in str(error)
            else:
                raise AssertionError("invalid keyword accepted")
            class Container:
                method = f
            item = Container()
            assert Container.method is f
            assert item.method(5, z=6) == (item, 5, 6)
            assert f.__get__(None, 42) is f
            assert f.__get__(item, 42)(5, z=6) == (item, 5, 6)
            descriptor_errors = []
            for function in (original, f):
                try:
                    function.__get__(None, None)
                except TypeError as error:
                    descriptor_errors.append(str(error))
                else:
                    raise AssertionError("invalid descriptor binding accepted")
            assert descriptor_errors[0] == descriptor_errors[1]
            code = original.__code__
            def changed(x, /, y=3, *, z=4):
                return "changed"
            f.__code__ = changed.__code__
            assert f(1) == "changed"
            f.__code__ = code
            assert f(1) == (1, 10, 20)
        "#},
        );
        let changed = globals.get_item("changed").unwrap().unwrap();
        // SAFETY: the compiler-owned reference describes native's signature and code.
        let error = unsafe { extension::wrap(&changed, &reference, native) }.unwrap_err();
        assert!(error.is_instance_of::<PyImportError>(py));
        // SAFETY: the same reference is used to reject a nonfunction before dispatch.
        let error =
            unsafe { extension::wrap(&py.None().into_bound(py), &reference, native) }.unwrap_err();
        assert!(error.is_instance_of::<PyImportError>(py));
    });
}

#[test]
fn implicit_descriptors_follow_the_method_name() {
    support::python(|py| {
        let globals = PyDict::new(py);
        support::run(
            py,
            &globals,
            indoc! {"
            def __new__(cls, x):
                return x

            def __init_subclass__(cls):
                return None

            plain = 1
            result = None
        "},
        );
        let new = globals.get_item("__new__").unwrap().unwrap();
        let init = globals.get_item("__init_subclass__").unwrap().unwrap();
        // SAFETY: each reference is this interpreter's marshal data for its function's code.
        let wrapped_new = unsafe { extension::wrap(&new, &reference(&new), native) }.unwrap();
        // SAFETY: as above.
        let wrapped_init = unsafe { extension::wrap(&init, &reference(&init), native) }.unwrap();
        let wrapped_new = wrapped_new.bind(py);
        let wrapped_init = wrapped_init.bind(py);
        globals.set_item("wrapped_new", wrapped_new).unwrap();
        globals.set_item("wrapped_init", wrapped_init).unwrap();
        globals
            .set_item("new_descriptor", extension::implicit(wrapped_new).unwrap())
            .unwrap();
        globals
            .set_item(
                "init_descriptor",
                extension::implicit(wrapped_init).unwrap(),
            )
            .unwrap();
        let plain = globals.get_item("plain").unwrap().unwrap();
        globals
            .set_item("plain_result", extension::implicit(&plain).unwrap())
            .unwrap();
        support::run(
            py,
            &globals,
            indoc! {"
            assert type(new_descriptor) is staticmethod
            assert new_descriptor.__func__ is wrapped_new
            assert type(init_descriptor) is classmethod
            assert init_descriptor.__func__ is wrapped_init
            assert plain_result is plain
            result = None
            "},
        );
    });
}

#[test]
fn native_callables_release_python_cycles() {
    support::python(|py| {
        let globals = PyDict::new(py);
        support::run(
            py,
            &globals,
            indoc! {"
            def f(x, /, y=3, *, z=4):
                return None

            result = None
        "},
        );
        let function = globals.get_item("f").unwrap().unwrap();
        // SAFETY: native uses this function's positional/keyword signature.
        let wrapped = unsafe { extension::wrap(&function, &reference(&function), native) }.unwrap();
        globals.set_item("f", &wrapped).unwrap();
        wrapped.bind(py).setattr("cycle", &wrapped).unwrap();
        let weak = py
            .import("weakref")
            .unwrap()
            .getattr("ref")
            .unwrap()
            .call1((&wrapped,))
            .unwrap();
        drop(wrapped);
        drop(function);
        drop(globals);
        py.import("gc").unwrap().call_method0("collect").unwrap();
        assert!(weak.call0().unwrap().is_none());
    });
}

#[test]
fn native_loops_let_python_threads_run() {
    unsafe extern "C" fn poll(
        function: *mut ffi::PyObject,
        args: *const *mut ffi::PyObject,
        nargs: usize,
        names: *mut ffi::PyObject,
    ) -> *mut ffi::PyObject {
        // SAFETY: the facade forwards the source's no-argument signature.
        unsafe {
            entry::call(
                function,
                args,
                nargs,
                names,
                &crate::NO_SIGNATURE,
                &[],
                |py, frame, _| {
                    let ticks = frame.globals.get_item("ticks")?.unwrap();
                    // A broken back edge must fail instead of hanging the suite.
                    let deadline = Instant::now() + Duration::from_secs(10);
                    while ticks.len()? == 0 && Instant::now() < deadline {
                        eval::back_edge(py)?;
                    }
                    Ok(PyBool::new(py, ticks.len()? != 0).to_owned().into_any())
                },
            )
        }
    }
    support::python(|py| {
        let globals = PyDict::new(py);
        support::run(
            py,
            &globals,
            indoc! {"
            def poll() -> bool:
                return False

            result = None
        "},
        );
        let function = globals.get_item("poll").unwrap().unwrap();
        // SAFETY: poll uses this interpreter's code and its no-argument signature.
        let wrapped = unsafe { extension::wrap(&function, &reference(&function), poll) }.unwrap();
        let ticks = PyList::empty(py);
        globals.set_item("ticks", &ticks).unwrap();
        let ticks = ticks.unbind();
        let ready = Arc::new(Barrier::new(2));
        let worker_ready = Arc::clone(&ready);
        let worker = thread::spawn(move || {
            worker_ready.wait();
            Python::attach(|py| ticks.bind(py).append(1).unwrap());
        });
        ready.wait();
        let result = wrapped.bind(py).call0();
        py.detach(|| worker.join().unwrap());
        assert!(result.unwrap().extract::<bool>().unwrap());
    });
}

#[cfg(all(windows, not(Py_3_12)))]
#[test]
fn direct_python_311_calls_guard_the_windows_stack() {
    unsafe extern "C" fn recursive(
        function: *mut ffi::PyObject,
        args: *const *mut ffi::PyObject,
        nargs: usize,
        names: *mut ffi::PyObject,
    ) -> *mut ffi::PyObject {
        // SAFETY: the facade forwards a call to the matching no-argument function.
        unsafe {
            entry::call(
                function,
                args,
                nargs,
                names,
                &crate::NO_SIGNATURE,
                &[],
                |_, frame, _| frame.globals.get_item("recurse")?.unwrap().call0(),
            )
        }
    }
    thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            support::python(|py| {
                let globals = PyDict::new(py);
                support::run(
                    py,
                    &globals,
                    indoc! {"
                    def recurse():
                        return recurse()

                    result = None
                "},
                );
                let function = globals.get_item("recurse").unwrap().unwrap();
                // SAFETY: recursive uses the source's no-argument signature.
                let wrapped =
                    unsafe { extension::wrap(&function, &reference(&function), recursive) }
                        .unwrap();
                globals.set_item("recurse", &wrapped).unwrap();
                let error = wrapped.bind(py).call0().unwrap_err();
                assert!(error.is_instance_of::<PyRecursionError>(py));
            });
        })
        .unwrap()
        .join()
        .unwrap();
}
