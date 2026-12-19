//! A native body runs for the calls whose arguments it takes, and the
//! function's source runs for the rest.

#![cfg(not(no_python))]

mod support;

use std::thread;

use indoc::indoc;
use pyo3::{
    Bound, PyAny, PyErr, PyResult, Python,
    exceptions::{PyRecursionError, PyValueError},
    ffi,
    sync::PyOnceLock,
    types::{PyAnyMethods as _, PyBool, PyDict, PyDictMethods as _, PyTuple, PyType},
};

use ferropy_cpython::{
    Global, define, entry, eval,
    functions::{self, Function},
};

static G: Global = Global::new("g");

// The body returns its arguments and the global `g`, so the result tells it
// apart from the source, which returns a list.
unsafe extern "C" fn body(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe {
        entry::call(func, args, nargsf, kwnames, 2, |py, frame, args| {
            let g = G.load(&frame.globals, &frame.builtins)?;
            Ok(PyTuple::new(py, [args[0].clone(), args[1].clone(), g])?.into_any())
        })
    }
}

// The body calls the function again until the recursion limit stops it.
unsafe extern "C" fn recurse(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe {
        entry::call(func, args, nargsf, kwnames, 0, |py, _, _| {
            let func = Bound::from_borrowed_ptr(py, func);
            func.call0()
        })
    }
}

// The body drops an error and returns whether its exception is gone.
unsafe extern "C" fn drops(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe {
        entry::call(func, args, nargsf, kwnames, 2, |py, _, _| {
            // Instances of a subclass, unlike those of `ValueError`, take
            // weak references.
            let problem = py.get_type::<PyType>().call1((
                "Problem",
                (py.get_type::<PyValueError>(),),
                PyDict::new(py),
            ))?;
            let exception = problem.call0()?;
            let weak = py.import("weakref")?.call_method1("ref", (&exception,))?;
            drop(PyErr::from_value(exception));
            Ok(PyBool::new(py, weak.call0()?.is_none())
                .to_owned()
                .into_any())
        })
    }
}

const F: &str = "def f(x, y=2):\n    return [x, y]\n";

static FUNCTIONS: PyOnceLock<[Function; 3]> = PyOnceLock::new();

// Define `f` from the file of one of `FUNCTIONS`, or return `None` where
// calls from Python cannot reach native bodies.
fn function<'py>(
    py: Python<'py>,
    globals: &Bound<'py, PyDict>,
    filename: &str,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let functions = FUNCTIONS.get_or_init(py, || {
        let reference = support::reference(py, F, "f");
        [
            Function {
                filename: "body.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference,
                entry: body,
            },
            Function {
                filename: "recurse.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference,
                entry: recurse,
            },
            Function {
                filename: "drops.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference,
                entry: drops,
            },
        ]
    });
    if !functions::attach(py, functions) {
        return Ok(None);
    }
    define(globals, filename, 1, F, 0)?;
    let f = globals.get_item("f")?.unwrap();
    functions::attach_to(&f)?;
    Ok(Some(f))
}

#[test]
fn calls_run_the_body_or_the_source() {
    support::python(|py| {
        let globals = PyDict::new(py);
        globals.set_item("g", "global").unwrap();
        if function(py, &globals, "body.py").unwrap().is_none() {
            return;
        }
        let result = support::run(
            py,
            &globals,
            indoc! {"
                results = [f(1), f(1, 3), f(1, y=3), f(x=1)]
                try:
                    f(1, 2, 3)
                except TypeError as e:
                    results.append(str(e))
                try:
                    f()
                except TypeError as e:
                    results.append(str(e))
                result = repr(results)
            "},
        );
        assert_eq!(
            result.to_string(),
            "[(1, 2, 'global'), (1, 3, 'global'), [1, 3], [1, 2], \
             'f() takes from 1 to 2 positional arguments but 3 were given', \
             \"f() missing 1 required positional argument: 'x'\"]"
        );
    });
}

// Before 3.14, native calls count against the C recursion limit, 10000
// calls on most platforms, which needs more stack than a test thread has
// in a debug build.
#[test]
fn native_recursion_raises_recursion_error() {
    const STACK: usize = 1 << 30;
    thread::Builder::new()
        .stack_size(STACK)
        .spawn(|| {
            support::python(|py| {
                let globals = PyDict::new(py);
                let Some(f) = function(py, &globals, "recurse.py").unwrap() else {
                    return;
                };
                let err = f.call0().unwrap_err();
                assert!(err.is_instance_of::<PyRecursionError>(py));
            });
        })
        .unwrap()
        .join()
        .unwrap();
}

// Python calls native bodies through C, where PyO3 has not attached the
// thread. A body still frees what it drops at once, as Python would,
// rather than when PyO3 next attaches.
#[test]
fn bodies_free_what_they_drop() {
    support::python(|py| {
        let globals = PyDict::new(py);
        let Some(f) = function(py, &globals, "drops.py").unwrap() else {
            return;
        };
        let f = f.as_ptr() as usize;
        let freed = py.detach(|| {
            // SAFETY: the thread holds the GIL between `PyGILState_Ensure`
            // and `PyGILState_Release`, and `globals` keeps `f` alive.
            unsafe {
                let state = ffi::PyGILState_Ensure();
                let result = ffi::PyObject_CallOneArg(f as *mut ffi::PyObject, ffi::Py_None());
                let freed = (!result.is_null()).then(|| result == ffi::Py_True());
                if result.is_null() {
                    ffi::PyErr_Print();
                } else {
                    ffi::Py_DECREF(result);
                }
                ffi::PyGILState_Release(state);
                freed
            }
        });
        assert_eq!(freed, Some(true));
    });
}

// A native loop that waits for another thread gives up the GIL when that
// thread asks for it, as a Python loop does, so the wait ends. 3.11 runs no
// native code.
#[test]
fn back_edges_let_waiting_threads_run() {
    support::python(|py| {
        if py.version_info() < (3, 12) {
            return;
        }
        let globals = PyDict::new(py);
        let ticks = support::run(
            py,
            &globals,
            indoc! {"
                import threading

                ticks = []
                go = threading.Event()
                ticker = threading.Thread(target=lambda: (go.wait(), ticks.append(1)))
                ticker.start()
                go.set()
                result = ticks
            "},
        );
        while ticks.len().unwrap() == 0 {
            eval::back_edge(py).unwrap();
        }
        support::run(py, &globals, "ticker.join()\nresult = None\n");
    });
}
