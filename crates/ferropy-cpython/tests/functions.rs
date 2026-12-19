//! Calls from Python must reach a native body attached to a function on
//! 3.12 and later, and run the source whenever the body no longer applies.

#![cfg(not(no_python))]

mod support;

use std::{
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};

use indoc::indoc;
use pyo3::{
    Borrowed, Bound, PyAny, Python, ffi,
    sync::PyOnceLock,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _},
};

use ferropy_cpython::{
    classes, define,
    functions::{self, Function},
    guard,
};

static DEFINED: AtomicUsize = AtomicUsize::new(0);
static SOURCE: AtomicUsize = AtomicUsize::new(0);
static NESTED: AtomicUsize = AtomicUsize::new(0);
static INITS: AtomicUsize = AtomicUsize::new(0);

// A native body negates its one argument, so its results tell it apart from
// the source, which adds `y`.
unsafe fn negate(
    calls: &AtomicUsize,
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    guard(|| unsafe {
        if !kwnames.is_null() || ffi::PyVectorcall_NARGS(nargsf) != 1 {
            return functions::call_source(func, args, nargsf, kwnames);
        }
        calls.fetch_add(1, Ordering::Relaxed);
        let py = Python::assume_attached();
        let x: Borrowed<'_, '_, PyAny> = Borrowed::from_ptr(py, *args);
        match x.neg() {
            Ok(result) => result.into_ptr(),
            Err(err) => {
                err.restore(py);
                ptr::null_mut()
            }
        }
    })
}

unsafe extern "C" fn defined(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe { negate(&DEFINED, func, args, nargsf, kwnames) }
}

unsafe extern "C" fn source(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe { negate(&SOURCE, func, args, nargsf, kwnames) }
}

unsafe extern "C" fn nested(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe { negate(&NESTED, func, args, nargsf, kwnames) }
}

// A native `__init__` stores its argument as the source does, and gives the
// class the allocator that keeps its calls on the entry.
unsafe extern "C" fn init(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    guard(|| unsafe {
        classes::reach_init(args, nargsf);
        if !kwnames.is_null() || ffi::PyVectorcall_NARGS(nargsf) != 2 {
            return functions::call_source(func, args, nargsf, kwnames);
        }
        INITS.fetch_add(1, Ordering::Relaxed);
        let py = Python::assume_attached();
        let instance: Borrowed<'_, '_, PyAny> = Borrowed::from_ptr(py, *args);
        let x: Borrowed<'_, '_, PyAny> = Borrowed::from_ptr(py, *args.add(1));
        match instance.setattr("x", x) {
            Ok(()) => py.None().into_ptr(),
            Err(err) => {
                err.restore(py);
                ptr::null_mut()
            }
        }
    })
}

static FUNCTIONS: PyOnceLock<[Function; 5]> = PyOnceLock::new();

// Give the functions their entries once, with the code their definitions
// compile to.
fn attach(py: Python<'_>) -> bool {
    let functions = FUNCTIONS.get_or_init(py, || {
        let (f, g) = (
            support::reference(py, F, "f"),
            support::reference(py, G, "f"),
        );
        [
            Function {
                filename: "defined.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference: f,
                entry: defined,
            },
            Function {
                filename: "source.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference: f,
                entry: source,
            },
            Function {
                filename: "nested.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference: g,
                entry: nested,
            },
            // A reference that does not read back, as a bug in ferropy
            // could write.
            Function {
                filename: "broken.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference: b"",
                entry: nested,
            },
            Function {
                filename: "classes.py",
                qualname: "C.__init__",
                line: 2,
                args: 2,
                reference: support::reference(py, C, "C.__init__"),
                entry: init,
            },
        ]
    });
    functions::attach(py, functions)
}

const F: &str = indoc! {"
    def f(x, y=1):
        return x + y
"};

// A definition whose constants hold a docstring and a nested code object.
const G: &str = indoc! {r#"
    def f(x, y=1):
        """Add `y` to `x`."""
        return (lambda: [x + v for v in (y,)])()[0]
"#};

const C: &str = indoc! {"
    class C:
        def __init__(self, x):
            self.x = x
"};

// A loop inside a function lets the interpreter specialize the call.
const CALLS: &str = indoc! {"
    def calls():
        return [f(i) for i in range(1000)]
    result = calls()
"};

// How many of `calls`' results came from the native body.
fn native(result: &Bound<'_, PyAny>) -> usize {
    let result: Vec<i64> = result.extract().unwrap();
    (0..).zip(result).filter(|&(i, x)| x == -i).count()
}

fn define_f(globals: &Bound<'_, PyDict>) {
    define(globals, "defined.py", 1, F, 0).unwrap();
}

#[test]
fn python_calls_reach_a_natively_defined_function() {
    support::python(|py| {
        let attached = attach(py);
        assert_eq!(attached, cfg!(Py_3_12));
        let globals = PyDict::new(py);
        define_f(&globals);
        let calls = native(&support::run(py, &globals, CALLS));
        let expected = if attached { 1000 } else { 0 };
        assert_eq!(
            (calls, DEFINED.load(Ordering::Relaxed)),
            (expected, expected)
        );

        // Calls the entry does not take run the source.
        let result = support::run(
            py,
            &globals,
            "result = (f(3, y=2), f(3, 4), type(f).__name__)",
        );
        assert_eq!(result.to_string(), "(5, 7, 'function')");

        // So does a function whose defaults, keyword defaults or code
        // changed.
        let result = support::run(
            py,
            &globals,
            indoc! {"
                f.__defaults__ = (10,)
                result = f(3)
            "},
        );
        assert_eq!(result.extract::<i64>().unwrap(), 13);
        define_f(&globals);
        let result = support::run(
            py,
            &globals,
            indoc! {"
                f.__code__ = (lambda x, y=1: x * y).__code__
                result = f(3)
            "},
        );
        assert_eq!(result.extract::<i64>().unwrap(), 3);
        define_f(&globals);
        let result = support::run(
            py,
            &globals,
            indoc! {"
                f.__kwdefaults__ = {}
                result = f(3)
            "},
        );
        assert_eq!(result.extract::<i64>().unwrap(), 4);

        // A function from other code keeps its source.
        define(&globals, "other.py", 1, F, 0).unwrap();
        let result = support::run(py, &globals, "result = f(3)");
        assert_eq!(result.extract::<i64>().unwrap(), 4);
    });
}

#[test]
fn python_calls_reach_a_function_that_source_defines() {
    support::python(|py| {
        let attached = attach(py);
        let globals = PyDict::new(py);
        let builtins = py.import("builtins").unwrap();
        // The call site in `apply` warms up on `other` first, so it would
        // specialize on `f`'s first call. Running the module twice creates
        // `f` again from the same code, after its calls specialized.
        let source = indoc! {"
            def other(x):
                return x
            def apply(fn, x):
                return fn(x)
            apply(other, 0)
            result = [apply(f, i) for i in range(1000)]
        "};
        let code = builtins
            .getattr("compile")
            .unwrap()
            .call1((format!("{F}{source}"), "source.py", "exec"))
            .unwrap();
        // On 3.12 and 3.13, `MAKE_FUNCTION` copies the code's version, which
        // specialized calls check, after the watcher attached the entry.
        let expected = if attached { 1000 } else { 0 };
        for run in 1..=2 {
            builtins
                .getattr("exec")
                .unwrap()
                .call1((&code, &globals))
                .unwrap();
            let calls = native(&globals.get_item("result").unwrap().unwrap());
            assert_eq!(calls, expected);
            assert_eq!(SOURCE.load(Ordering::Relaxed), run * calls);
        }
    });
}

// Code that `exec` compiles from edited source has the same filename,
// qualname, first line and arguments as the native body's, and must still
// run its own source.
#[test]
fn edited_source_runs_its_own_code() {
    support::python(|py| {
        let attached = attach(py);
        assert_eq!(attached, cfg!(Py_3_12));
        let globals = PyDict::new(py);
        let edited = F.replace("x + y", "x - y");
        define(&globals, "defined.py", 1, &edited, 0).unwrap();
        let result = support::run(py, &globals, CALLS);
        let result: Vec<i64> = result.extract().unwrap();
        assert_eq!(result, (-1..999).collect::<Vec<_>>());
    });
}

// The reference holds the definition's docstring and nested code. A module
// compiled at another optimization level, here without its docstring, runs
// its source.
#[test]
fn nested_code_and_docstrings_match_at_the_same_optimization_level() {
    support::python(|py| {
        let attached = attach(py);
        assert_eq!(attached, cfg!(Py_3_12));
        let globals = PyDict::new(py);
        define(&globals, "nested.py", 1, G, 0).unwrap();
        let calls = native(&support::run(py, &globals, CALLS));
        let expected = if attached { 1000 } else { 0 };
        assert_eq!(
            (calls, NESTED.load(Ordering::Relaxed)),
            (expected, expected)
        );

        let optimize: i64 = py
            .import("sys")
            .unwrap()
            .getattr("flags")
            .unwrap()
            .getattr("optimize")
            .unwrap()
            .extract()
            .unwrap();
        assert_eq!(optimize, 0);
        let globals = PyDict::new(py);
        let builtins = py.import("builtins").unwrap();
        let code = builtins
            .getattr("compile")
            .unwrap()
            .call1((G, "nested.py", "exec", 0, true, 2))
            .unwrap();
        builtins
            .getattr("exec")
            .unwrap()
            .call1((code, &globals))
            .unwrap();
        let calls = native(&support::run(py, &globals, CALLS));
        assert_eq!((calls, NESTED.load(Ordering::Relaxed)), (0, expected));
    });
}

// A reference that fails to read back is reported once, and every function
// from that code runs its source.
#[test]
fn a_reference_that_fails_is_reported_once() {
    support::python(|py| {
        let attached = attach(py);
        let globals = PyDict::new(py);
        support::run(
            py,
            &globals,
            indoc! {"
                import sys
                reports = []
                sys.unraisablehook = lambda report: reports.append(report.exc_type)
                result = None
            "},
        );
        for _ in 0..2 {
            define(&globals, "broken.py", 1, F, 0).unwrap();
        }
        let reports = support::run(py, &globals, "result = [t.__name__ for t in reports]");
        let expected: &[&str] = if attached { &["EOFError"] } else { &[] };
        assert_eq!(reports.extract::<Vec<String>>().unwrap(), expected);
        assert_eq!(native(&support::run(py, &globals, CALLS)), 0);
    });
}

// From 3.13 the interpreter specializes a call of a class into one that
// runs `__init__`'s code without calling the function, unless the class
// has an allocator of its own, which the native `__init__` gives it. The
// class still allocates, copies and subclasses as from source.
#[test]
fn python_calls_of_a_class_reach_its_native_init() {
    support::python(|py| {
        let attached = attach(py);
        let globals = PyDict::new(py);
        define(&globals, "classes.py", 1, C, 0).unwrap();
        let result = support::run(
            py,
            &globals,
            indoc! {"
                def construct():
                    return [C(i).x for i in range(10000)]
                result = construct()
            "},
        );
        assert_eq!(
            result.extract::<Vec<i64>>().unwrap(),
            (0..10000).collect::<Vec<_>>()
        );
        let expected = if attached { 10000 } else { 0 };
        assert_eq!(INITS.load(Ordering::Relaxed), expected);

        let result = support::run(
            py,
            &globals,
            indoc! {"
                import copy

                class D(C):
                    def __init__(self, x):
                        super().__init__(x + 1)

                bare = object.__new__(C)
                result = (
                    hasattr(bare, 'x'),
                    copy.copy(C(5)).x,
                    copy.deepcopy(C(6)).x,
                    D(1).x,
                    type(D(1)).__name__,
                    C.__new__ is object.__new__,
                    type(C) is type,
                    repr(C.__init__).startswith('<function C.__init__ at '),
                )
            "},
        );
        assert_eq!(
            result.to_string(),
            "(False, 5, 6, 2, 'D', True, True, True)"
        );
    });
}
