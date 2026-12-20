//! A native body runs for the calls whose arguments it takes, and the
//! function's source runs for the rest.

#![cfg(not(no_python))]

mod support;

#[cfg(all(feature = "extension", not(Py_GIL_DISABLED)))]
#[path = "entry/extension.rs"]
mod extension;

use std::{env, process::Command, thread};
#[cfg(Py_GIL_DISABLED)]
use std::{
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use indoc::indoc;
use pyo3::{
    Bound, PyAny, PyErr, PyResult, Python,
    exceptions::{PyKeyboardInterrupt, PyRecursionError, PyValueError, PyZeroDivisionError},
    ffi,
    sync::PyOnceLock,
    types::{PyAnyMethods as _, PyBool, PyDict, PyDictMethods as _, PyTuple, PyType},
};

use ferropy_cpython::{
    Global, Site, define, entry, eval,
    functions::{self, Function},
};

static G: Global = Global::new("g");

static F_SIGNATURE: entry::Signature = entry::Signature {
    positional: 2,
    posonly: 0,
    names: &["x", "y"],
};

// No parameters, so the body takes only calls without arguments.
static NO_SIGNATURE: entry::Signature = entry::Signature {
    positional: 0,
    posonly: 0,
    names: &[],
};

// The body returns its arguments and the global `g`, so the result tells it
// apart from the source, which returns a list.
unsafe extern "C" fn body(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe {
        entry::call(
            func,
            args,
            nargsf,
            kwnames,
            &F_SIGNATURE,
            &[],
            |py, frame, args| {
                let g = G.load(&frame.globals, &frame.builtins)?;
                Ok(PyTuple::new(py, [args[0].clone(), args[1].clone(), g])?.into_any())
            },
        )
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
        entry::call(
            func,
            args,
            nargsf,
            kwnames,
            &NO_SIGNATURE,
            &[],
            |py, _, _| {
                let func = Bound::from_borrowed_ptr(py, func);
                func.call0()
            },
        )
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
        entry::call(
            func,
            args,
            nargsf,
            kwnames,
            &F_SIGNATURE,
            &[],
            |py, _, _| {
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
            },
        )
    }
}

// Where `raises` raises: an instruction on the line of `F`'s body.
static RAISES_SITES: [Site; 1] = [Site {
    lasti: 4,
    line: 2,
    constant: None,
}];

// The body raises at its one site.
unsafe extern "C" fn raises(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe {
        entry::call(
            func,
            args,
            nargsf,
            kwnames,
            &F_SIGNATURE,
            &RAISES_SITES,
            |_, frame, _| frame.at(Err(PyZeroDivisionError::new_err("raised")), 0),
        )
    }
}

const F: &str = "def f(x, y=2):\n    return [x, y]\n";

const KEYWORDS: &str = "def f(a, /, b, c=3, *, d, e=5):\n    return [a, b, c, d, e]\n";

static KEYWORDS_SIGNATURE: entry::Signature = entry::Signature {
    positional: 3,
    posonly: 1,
    names: &["a", "b", "c", "d", "e"],
};

// The body returns its arguments as a tuple, where the source returns a
// list.
unsafe extern "C" fn keywords(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe {
        entry::call(
            func,
            args,
            nargsf,
            kwnames,
            &KEYWORDS_SIGNATURE,
            &[],
            |py, _, args| Ok(PyTuple::new(py, args)?.into_any()),
        )
    }
}

// Keyword-only parameters that both have defaults.
const KWONLY: &str = "def f(*, d=1, e=2):\n    return [d, e]\n";

static KWONLY_SIGNATURE: entry::Signature = entry::Signature {
    positional: 0,
    posonly: 0,
    names: &["d", "e"],
};

// The body returns its arguments as a tuple, where the source returns a
// list.
unsafe extern "C" fn kwonly(
    func: *mut ffi::PyObject,
    args: *const *mut ffi::PyObject,
    nargsf: usize,
    kwnames: *mut ffi::PyObject,
) -> *mut ffi::PyObject {
    unsafe {
        entry::call(
            func,
            args,
            nargsf,
            kwnames,
            &KWONLY_SIGNATURE,
            &[],
            |py, _, args| Ok(PyTuple::new(py, args)?.into_any()),
        )
    }
}

static FUNCTIONS: PyOnceLock<[Function; 6]> = PyOnceLock::new();

// Give the functions their entries once, with the code their definitions
// compile to, and return whether calls from Python reach them.
fn attach(py: Python<'_>) -> bool {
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
                filename: "keywords.py",
                qualname: "f",
                line: 1,
                args: 3,
                reference: support::reference(py, KEYWORDS, "f"),
                entry: keywords,
            },
            Function {
                filename: "kwonly.py",
                qualname: "f",
                line: 1,
                args: 0,
                reference: support::reference(py, KWONLY, "f"),
                entry: kwonly,
            },
            Function {
                filename: "drops.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference,
                entry: drops,
            },
            Function {
                filename: "raises.py",
                qualname: "f",
                line: 1,
                args: 2,
                reference,
                entry: raises,
            },
        ]
    });
    functions::attach(py, functions)
}

// Define `f` from the file of one of `FUNCTIONS`, or return `None` where
// calls from Python cannot reach native bodies.
fn function<'py>(
    py: Python<'py>,
    globals: &Bound<'py, PyDict>,
    filename: &str,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    if !attach(py) {
        return Ok(None);
    }
    define(globals, filename, 1, F, 0)?;
    Ok(Some(globals.get_item("f")?.unwrap()))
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
            "[(1, 2, 'global'), (1, 3, 'global'), (1, 3, 'global'), (1, 2, 'global'), \
             'f() takes from 1 to 2 positional arguments but 3 were given', \
             \"f() missing 1 required positional argument: 'x'\"]"
        );
    });
}

#[test]
fn raising_bodies_add_traceback_entries() {
    support::python(|py| {
        let globals = PyDict::new(py);
        if function(py, &globals, "raises.py").unwrap().is_none() {
            return;
        }
        let result = support::run(
            py,
            &globals,
            indoc! {"
                try:
                    f(1)
                except ZeroDivisionError as e:
                    tb = e.__traceback__.tb_next
                    result = (
                        tb.tb_lineno,
                        tb.tb_lasti,
                        tb.tb_frame.f_code is f.__code__,
                        tb.tb_frame.f_globals is globals(),
                        tb.tb_next,
                    )
            "},
        );
        assert_eq!(result.to_string(), "(2, 4, True, True, None)");
    });
}

// Exercise the physical guard on older Windows builds, whose CPython guard
// only counts C calls. Other builds need room for the native debug frames.
#[test]
fn native_recursion_raises_recursion_error() {
    const STACK: usize = if cfg!(all(windows, Py_3_12, not(Py_3_14))) {
        1 << 20
    } else {
        1 << 30
    };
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
                assert_eq!(
                    err.value(py).to_string(),
                    "maximum recursion depth exceeded"
                );
                let sys = py.import("sys").unwrap();
                let limit: usize = sys
                    .call_method0("getrecursionlimit")
                    .unwrap()
                    .extract()
                    .unwrap();
                sys.call_method1("setrecursionlimit", (100,)).unwrap();
                for _ in 0..3 {
                    let err = f.call0().unwrap_err();
                    assert!(err.is_instance_of::<PyRecursionError>(py));
                    assert_eq!(
                        err.value(py).to_string(),
                        "maximum recursion depth exceeded"
                    );
                }
                sys.call_method1("setrecursionlimit", (limit,)).unwrap();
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

// A waiting native loop must release the GIL for the other thread.
#[test]
fn back_edges_let_waiting_threads_run() {
    support::python(|py| {
        #[cfg(Py_GIL_DISABLED)]
        if !support::native_entries_supported(py) {
            return;
        }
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

// A pending signal raises at the next back edge, as in a Python loop.
#[test]
fn back_edges_raise_pending_signals() {
    const CHILD: &str = "FERROPY_SIGNAL_TEST_CHILD";
    if env::var_os(CHILD).is_none() {
        // Signal handlers belong to the thread that initialized the interpreter.
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "back_edges_raise_pending_signals", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        return;
    }
    support::python(|py| {
        #[cfg(Py_GIL_DISABLED)]
        if !support::native_entries_supported(py) {
            return;
        }
        let globals = PyDict::new(py);
        let handler =
            "import signal\nresult = signal.signal(signal.SIGINT, signal.default_int_handler)\n";
        let previous = support::run(py, &globals, handler);
        eval::back_edge(py).unwrap();
        // SAFETY: the thread is attached.
        unsafe { ffi::PyErr_SetInterrupt() };
        let error = eval::back_edge(py).unwrap_err();
        assert!(error.is_instance_of::<PyKeyboardInterrupt>(py), "{error}");
        eval::back_edge(py).unwrap();
        globals.set_item("previous", previous).unwrap();
        support::run(
            py,
            &globals,
            "signal.signal(signal.SIGINT, previous)\nresult = None\n",
        );
    });
}

// Keyword arguments bind natively as `CPython` binds them, and calls that
// do not bind raise the source's own `TypeError`.
#[test]
fn keywords_bind_as_cpython_binds_them() {
    support::python(|py| {
        if !attach(py) {
            return;
        }
        let globals = PyDict::new(py);
        define(&globals, "keywords.py", 1, KEYWORDS, 0).unwrap();
        globals.set_item("source", KEYWORDS).unwrap();
        let result = support::run(
            py,
            &globals,
            indoc! {"
                exec(compile(source, 'other.py', 'exec'), other := {})
                class Key(str):
                    def __eq__(self, other):
                        return False
                    __hash__ = str.__hash__
                calls = [
                    lambda f: f(1, 2, d=4),
                    lambda f: f(1, b=2, d=4),
                    lambda f: f(1, 2, 0, d=4, e=6),
                    lambda f: f(1, e=6, d=4, b=2, c=0),
                    lambda f: f(1, 2, **{'d': 4}),
                    lambda f: f(a=1, b=2, d=4),
                    lambda f: f(1, 2),
                    lambda f: f(1, 2, d=4, z=0),
                    lambda f: f(1, 2, b=2, d=4),
                    lambda f: f(1, 2, 3, 4, d=4),
                    lambda f: f(1),
                    lambda f: f(1, 2, **{Key('d'): 4}),
                ]
                result = []
                for call in calls:
                    outcomes = []
                    for function in [f, other['f']]:
                        try:
                            outcomes.append(type(call(function)).__name__)
                        except TypeError as e:
                            outcomes.append(str(e))
                    result.append(outcomes)
            "},
        );
        let outcomes: Vec<[String; 2]> = result.extract().unwrap();
        for [native, source] in &outcomes[..5] {
            assert_eq!((native.as_str(), source.as_str()), ("tuple", "list"));
        }
        for [native, source] in &outcomes[5..] {
            assert_eq!(native, source);
            assert!(native.starts_with("f() "), "{native}");
        }
    });
}

// Non-string default keys may run `__eq__` and replace `__kwdefaults__`.
// Such calls must use source binding, including its lookup count and errors.
#[test]
fn keyword_defaults_bind_as_cpython_binds_them() {
    support::python(|py| {
        if !attach(py) {
            return;
        }
        let globals = PyDict::new(py);
        define(&globals, "kwonly.py", 1, KWONLY, 0).unwrap();
        globals.set_item("source", KWONLY).unwrap();
        let result = support::run(
            py,
            &globals,
            indoc! {"
                exec(compile(source, 'other.py', 'exec'), other := {})

                # Looking up `d` replaces the defaults that `e` reads.
                class Rebinds:
                    def __init__(self, function):
                        self.function = function
                    def __hash__(self):
                        return hash('d')
                    def __eq__(self, other):
                        self.function.__kwdefaults__ = {'d': 7, 'e': 49}
                        return False

                # Once armed, looking up `d` counts the lookups and raises
                # if `error` is set.
                class Counts:
                    def __init__(self, error):
                        self.error = error
                        self.armed = False
                        self.calls = 0
                    def __hash__(self):
                        return hash('d')
                    def __eq__(self, other):
                        if not self.armed:
                            return False
                        self.calls += 1
                        if self.error:
                            raise LookupError('eq')
                        return False

                # Assigning `__kwdefaults__` gives the function back its
                # source, so change the dict in place.
                def call(function, kwdefaults, key=None):
                    if kwdefaults is not None:
                        function.__kwdefaults__.clear()
                        function.__kwdefaults__.update(kwdefaults)
                    if key:
                        key.armed = True
                    try:
                        result = function()
                    except (LookupError, TypeError) as e:
                        return repr(e)
                    return type(result).__name__, list(result)

                result = []
                for function in [f, other['f']]:
                    raising = Counts(error=True)
                    missing = Counts(error=False)
                    calls = [
                        call(function, {'d': 1, 'e': 2}),
                        call(function, {raising: 0, 'd': 1, 'e': 2}, raising),
                        call(function, {missing: 0, 'd': 1}, missing),
                        call(function, {'d': 3, 'e': 4}),
                    ]
                    # Building this dict runs the key's `__eq__`, which
                    # assigns `__kwdefaults__` and so gives the function back
                    # its source, so it comes last. `CPython` borrows the
                    # defaults it reads, so keep the dict and its key alive
                    # past the call.
                    replaced = {Rebinds(function): 0, 'd': 1, 'e': 42}
                    function.__kwdefaults__ = replaced
                    calls.append(call(function, None))
                    calls.append([raising.calls, missing.calls])
                    result.append([repr(call) for call in calls])
            "},
        );
        let [native, source]: [Vec<String>; 2] = result.extract().unwrap();
        // Defaults with string keys bind natively.
        assert_eq!(
            [&native[0], &native[3]],
            ["('tuple', [1, 2])", "('tuple', [3, 4])"]
        );
        assert_eq!(
            [&source[0], &source[3]],
            ["('list', [1, 2])", "('list', [3, 4])"]
        );
        // Others run the source, as the list shows, and match `CPython`.
        for index in [1, 2, 4] {
            assert_eq!(native[index], source[index]);
        }
        assert_eq!(
            [&source[1], &source[2], &source[4]],
            [
                r#""LookupError('eq')""#,
                r#"'TypeError("f() missing 1 required keyword-only argument: \'e\'")'"#,
                "('list', [1, 49])",
            ]
        );
        // The key's `__eq__` runs as often in both. That count depends on
        // the hash seed, since probing may meet the key more than once.
        assert_eq!(native[5], source[5]);
    });
}

#[cfg(Py_GIL_DISABLED)]
#[test]
fn free_threaded_back_edges_acknowledge_collection() {
    const CHILD: &str = "FERROPY_STOP_WORLD_CHILD";
    if env::var_os(CHILD).is_none() {
        let status = support::run_within(
            Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "free_threaded_back_edges_acknowledge_collection",
                    "--nocapture",
                ])
                .env(CHILD, "1"),
            Duration::from_secs(20),
        );
        assert!(status.success(), "{status}");
        return;
    }
    support::python(|py| {
        if !support::native_entries_supported(py) {
            assert!(!functions::attach(py, &[]));
            let error = eval::back_edge(py).unwrap_err();
            assert_eq!(
                error.value(py).to_string(),
                "native free-threaded loops require CPython 3.14.11 or 3.15.3 or later"
            );
            let globals = PyDict::new(py);
            let function = support::run(
                py,
                &globals,
                indoc! {"
                    def source():
                        return 'source'
                    result = source
                "},
            );
            // SAFETY: the live function receives a vectorcall with no arguments.
            let result = unsafe {
                entry::call(
                    function.as_ptr(),
                    ptr::null(),
                    0,
                    ptr::null_mut(),
                    &NO_SIGNATURE,
                    &[],
                    |py, _, _| Ok(py.None().into_bound(py)),
                )
            };
            // SAFETY: the vectorcall returns a new reference or an exception.
            let result = unsafe { Bound::from_owned_ptr_or_err(py, result) }.unwrap();
            assert_eq!(result.extract::<String>().unwrap(), "source");
            return;
        }
        assert!(functions::attach(py, &[]));
        let sys = py.import("sys").unwrap();
        let collect = py
            .import("gc")
            .unwrap()
            .getattr("collect")
            .unwrap()
            .unbind();
        let globals = PyDict::new(py);
        let calls = support::run(
            py,
            &globals,
            indoc! {"
            import sys
            calls = []
            def profile(frame, event, arg):
                if event == 'call':
                    calls.append(frame.f_code.co_name)
            sys.setprofile(profile)
            result = calls
        "},
        );
        let done = Arc::new(AtomicBool::new(false));
        let worker_done = Arc::clone(&done);
        let worker = thread::spawn(move || {
            Python::attach(|py| {
                collect.bind(py).call0().unwrap();
                worker_done.store(true, Ordering::Release);
            });
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done.load(Ordering::Acquire) && Instant::now() < deadline {
            eval::back_edge(py).unwrap();
        }
        let completed = done.load(Ordering::Acquire);
        py.detach(|| worker.join().unwrap());
        sys.call_method1("setprofile", (py.None(),)).unwrap();
        assert!(
            completed,
            "collection did not finish during the attached native loop"
        );
        assert_eq!(
            calls.extract::<Vec<String>>().unwrap(),
            Vec::<String>::new()
        );
    });
}
