//! `raise` and `except` must leave the same exceptions, causes, contexts
//! and handled exception as the statements do in Python.

#![cfg(not(no_python))]

mod support;

use std::{
    ffi::CString,
    panic::{self, AssertUnwindSafe},
};

use pyo3::{
    Bound, PyAny, PyErr, PyResult, Python,
    exceptions::{PyKeyError, PyValueError},
    types::{PyAnyMethods as _, PyDict, PyTuple},
};

use ferropy_cpython::errors;

// Objects to raise, defined in Python.
const OBJECTS: &str = r"
class NotAnException:
    pass
class Weird(Exception):
    def __new__(cls):
        return 1
class Other(Exception):
    def __new__(cls):
        return ValueError('other')
class Base(Exception):
    def __new__(cls, *args):
        return Exception.__new__(Derived if cls is Base else cls, *args)
class Derived(Base):
    pass
instance = ValueError('instance')
";

fn objects(py: Python<'_>) -> Bound<'_, PyDict> {
    let globals = PyDict::new(py);
    py.run(&CString::new(OBJECTS).unwrap(), Some(&globals), None)
        .unwrap();
    globals
}

// The exception that running `code` in `globals` raises.
fn raised<'py>(py: Python<'py>, globals: &Bound<'py, PyDict>, code: &str) -> PyErr {
    py.run(&CString::new(code).unwrap(), Some(globals), None)
        .unwrap_err()
}

// The exception's type and message, cause, context and whether the
// context is suppressed.
fn describe(py: Python<'_>, err: &PyErr) -> String {
    let value = err.value(py);
    let part = |name: &str| {
        let part = value.getattr(name).unwrap();
        if part.is_none() {
            "None".to_owned()
        } else {
            format!("{}: {part}", part.get_type())
        }
    };
    format!(
        "{}: {} cause={} context={} suppress={}",
        value.get_type(),
        value,
        part("__cause__"),
        part("__context__"),
        value.getattr("__suppress_context__").unwrap()
    )
}

#[test]
fn raise_matches_cpython() {
    support::python(|py| {
        let globals = objects(py);
        for expression in [
            "KeyError",
            "instance",
            "NotAnException",
            "NotAnException()",
            "Weird",
            "Other",
            "Base",
            "1",
        ] {
            let exc = py
                .eval(&CString::new(expression).unwrap(), Some(&globals), None)
                .unwrap();
            let actual = describe(py, &errors::raise(py, &exc));
            let expected = describe(py, &raised(py, &globals, &format!("raise {expression}")));
            assert_eq!(actual, expected, "raise {expression}");
        }
    });
}

#[test]
fn raise_from_matches_cpython() {
    support::python(|py| {
        let globals = objects(py);
        for cause in [
            "None",
            "KeyError",
            "KeyError('cause')",
            "NotAnException",
            "Weird",
            "1",
        ] {
            for exc in ["ValueError", "NotAnException", "Other", "Base"] {
                let object = |code: &str| {
                    py.eval(&CString::new(code).unwrap(), Some(&globals), None)
                        .unwrap()
                };
                let actual = describe(py, &errors::raise_from(py, &object(exc), &object(cause)));
                let expected = describe(
                    py,
                    &raised(py, &globals, &format!("raise {exc} from {cause}")),
                );
                assert_eq!(actual, expected, "raise {exc} from {cause}");
            }
        }
    });
}

// Inside an except clause, a new exception takes the handled one as its
// context, `sys.exception()` returns it, and a bare `raise` raises it.
#[test]
fn handling_matches_an_except_clause() {
    support::python(|py| {
        let sys = py.import("sys").unwrap();
        let globals = objects(py);
        let first = errors::raise(py, &py.get_type::<PyKeyError>());
        let outer = errors::handling(py, &first, || {
            assert!(sys.call_method0("exception")?.is(first.value(py)));
            let inner = errors::raise(py, &py.get_type::<PyValueError>());
            Err::<(), _>(inner)
        })
        .unwrap_err();
        assert!(sys.call_method0("exception").unwrap().is_none());
        let expected = describe(
            py,
            &raised(
                py,
                &globals,
                "try:\n    raise KeyError\nexcept KeyError:\n    raise ValueError",
            ),
        );
        assert_eq!(describe(py, &outer), expected);

        let again = errors::handling(py, &first, || Err::<(), _>(errors::reraise(py))).unwrap_err();
        assert!(again.value(py).is(first.value(py)));
        let expected = describe(py, &raised(py, &globals, "raise"));
        assert_eq!(describe(py, &errors::reraise(py)), expected);
    });
}

// A panic in the clause still restores the previous handled exception.
#[test]
fn handling_restores_after_a_panic() {
    support::python(|py| {
        let sys = py.import("sys").unwrap();
        let err = errors::raise(py, &py.get_type::<PyKeyError>());
        let panicked = panic::catch_unwind(AssertUnwindSafe(|| {
            errors::handling(py, &err, || -> PyResult<()> { panic!("in the clause") })
        }));
        assert!(panicked.is_err());
        assert!(sys.call_method0("exception").unwrap().is_none());
    });
}

// Classes in an except clause must derive from BaseException, and the
// TypeError raised otherwise takes the handled exception as its context.
#[test]
fn matches_follows_check_exc_match() {
    support::python(|py| {
        let globals = objects(py);
        let err = errors::raise(py, &py.get_type::<PyKeyError>());
        let class = |code: &str| {
            py.eval(&CString::new(code).unwrap(), Some(&globals), None)
                .unwrap()
        };
        let cases: [(&str, Bound<'_, PyAny>); 5] = [
            ("KeyError", class("KeyError")),
            ("LookupError", class("LookupError")),
            ("ValueError", class("ValueError")),
            (
                "(ValueError, KeyError)",
                PyTuple::new(py, [class("ValueError"), class("KeyError")])
                    .unwrap()
                    .into_any(),
            ),
            ("NotAnException", class("NotAnException")),
        ];
        for (code, class) in cases {
            let actual = errors::handling(py, &err, || errors::matches(py, &err, &class));
            let source = format!("try:\n    raise KeyError\nexcept {code}:\n    result = True");
            let mut run = py.run(&CString::new(source).unwrap(), Some(&globals), None);
            if run
                .as_ref()
                .is_err_and(|err| err.is_instance_of::<PyKeyError>(py))
            {
                run = Ok(());
                globals.set_item("result", false).unwrap();
            }
            match (actual, run) {
                (Ok(matched), Ok(())) => {
                    assert_eq!(
                        matched,
                        globals
                            .get_item("result")
                            .unwrap()
                            .extract::<bool>()
                            .unwrap(),
                        "{code}"
                    );
                    globals.del_item("result").ok();
                }
                (Err(actual), Err(expected)) => {
                    assert_eq!(describe(py, &actual), describe(py, &expected), "{code}");
                }
                (actual, expected) => panic!("{code}: {actual:?} against {expected:?}"),
            }
        }
    });
}

// A deferred error takes the exception handled when it is normalized as its
// context, as one raised there does, and a raised one keeps its own.
#[test]
fn normalize_sets_the_context_where_it_runs() {
    support::python(|py| {
        let globals = objects(py);
        let first = errors::raise(py, &py.get_type::<PyKeyError>());
        let deferred = errors::handling(py, &first, || {
            Ok(errors::normalize(py, PyValueError::new_err("deferred")))
        })
        .unwrap();
        let expected = raised(
            py,
            &globals,
            "try:\n    raise KeyError\nexcept KeyError:\n    raise ValueError('deferred')",
        );
        assert_eq!(describe(py, &deferred), describe(py, &expected));

        let raised_outside = errors::raise(py, &py.get_type::<PyValueError>());
        let value = raised_outside.value(py).clone();
        let kept =
            errors::handling(py, &first, || Ok(errors::normalize(py, raised_outside))).unwrap();
        assert!(kept.value(py).is(&value));
        assert!(value.getattr("__context__").unwrap().is_none());
    });
}
