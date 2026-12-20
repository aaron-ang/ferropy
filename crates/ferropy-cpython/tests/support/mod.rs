// Each binary uses only some of the helpers.
#![allow(dead_code)]

use std::{
    env,
    ffi::CString,
    process::{Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

use pyo3::{
    Bound, PyAny, Python,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _},
};

/// Run `test` with the GIL held, after checking that the interpreter is
/// the release that `FERROPY_TEST_PYTHON` names, if any.
pub fn python<R>(test: impl for<'py> FnOnce(Python<'py>) -> R) -> R {
    Python::initialize();
    Python::attach(|py| {
        if let Ok(expected) = env::var("FERROPY_TEST_PYTHON") {
            let info = py.import("sys").unwrap().getattr("version_info").unwrap();
            let (major, minor): (u8, u8) = (
                info.getattr("major").unwrap().extract().unwrap(),
                info.getattr("minor").unwrap().extract().unwrap(),
            );
            assert_eq!(
                format!("{major}.{minor}"),
                expected,
                "PYO3_PYTHON names another release"
            );
        }
        test(py)
    })
}

/// The code that the module `source` compiles the definition of `qualname`
/// to, as the build writes it with `marshal`. A method's code is in its
/// class body's code.
pub fn reference(py: Python<'_>, source: &str, qualname: &str) -> &'static [u8] {
    fn find<'py>(code: &Bound<'py, PyAny>, qualname: &str) -> Option<Bound<'py, PyAny>> {
        let constants = code.getattr("co_consts").ok()?;
        constants
            .try_iter()
            .unwrap()
            .map(Result::unwrap)
            .find_map(|constant| {
                let name = constant.getattr("co_qualname").ok()?;
                if name.eq(qualname).unwrap() {
                    Some(constant)
                } else {
                    find(&constant, qualname)
                }
            })
    }

    let module = py
        .import("builtins")
        .unwrap()
        .getattr("compile")
        .unwrap()
        .call1((source, "reference.py", "exec", 0, true, 0))
        .unwrap();
    let code = find(&module, qualname).unwrap();
    let bytes: Vec<u8> = py
        .import("marshal")
        .unwrap()
        .call_method1("dumps", (code,))
        .unwrap()
        .extract()
        .unwrap();
    Box::leak(bytes.into_boxed_slice())
}

/// Run `code` in the namespace `globals` and return what it binds to
/// `result`.
pub fn run<'py>(py: Python<'py>, globals: &Bound<'py, PyDict>, code: &str) -> Bound<'py, PyAny> {
    py.run(&CString::new(code).unwrap(), Some(globals), None)
        .unwrap();
    globals.get_item("result").unwrap().unwrap()
}

/// Run a child to completion, killing and reaping it if its deadline expires.
pub fn run_within(command: &mut Command, limit: Duration) -> ExitStatus {
    let mut child = command.spawn().unwrap();
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("{command:?} did not finish within {limit:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Whether this interpreter can attach native entries when watcher slots are free.
pub fn native_entries_supported(py: Python<'_>) -> bool {
    #[cfg(Py_GIL_DISABLED)]
    {
        let version = py.version_info();
        (version >= (3, 14, 11) && version < (3, 15)) || version >= (3, 15, 3)
    }
    #[cfg(not(Py_GIL_DISABLED))]
    {
        py.version_info() >= (3, 12)
    }
}
