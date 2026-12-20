//! Operations on lists and dicts must give the results and errors that the
//! same expressions give in Python, for exact instances and subclasses.

#![cfg(not(no_python))]

mod support;

use std::ffi::CString;

use pyo3::{
    Bound, IntoPyObject as _, PyAny, PyResult, Python,
    types::{PyAnyMethods as _, PyDict},
};

use ferropy_cpython::list;

const OBJECTS: &str = r"
import builtins
class Loud(list):
    def append(self, item):
        super().append(item * 10)
    def __getitem__(self, index):
        return ('loud', index)
    def __len__(self):
        return 99
class Default(dict):
    def get(self, key, default=None):
        return ('get', key, default)
    def __getitem__(self, key):
        return ('getitem', key)
    def __setitem__(self, key, value):
        super().__setitem__(key, value * 2)
class Missing(dict):
    def __missing__(self, key):
        return ('missing', key)
def fake_len(value):
    return -1
builtins_dict = builtins.__dict__
";

fn objects(py: Python<'_>) -> Bound<'_, PyDict> {
    let globals = PyDict::new(py);
    py.run(&CString::new(OBJECTS).unwrap(), Some(&globals), None)
        .unwrap();
    globals
}

fn eval<'py>(globals: &Bound<'py, PyDict>, code: &str) -> PyResult<Bound<'py, PyAny>> {
    globals
        .py()
        .eval(&CString::new(code).unwrap(), Some(globals), None)
}

// A result's `repr`, or the class and arguments of the error.
fn outcome(py: Python<'_>, result: PyResult<Bound<'_, PyAny>>) -> String {
    match result {
        Ok(value) => value.repr().unwrap().to_string(),
        Err(err) => {
            let value = err.value(py);
            let args = value.getattr("args").unwrap();
            format!("raised {} {}", value.get_type(), args.repr().unwrap())
        }
    }
}

#[test]
fn lists_append_like_python() {
    support::python(|py| {
        let globals = objects(py);
        for container in ["[1]", "Loud([1])"] {
            let xs = eval(&globals, container).unwrap();
            let item = 2i64.into_pyobject(py).unwrap().into_any();
            let result = list::Append::load(xs.clone()).and_then(|append| append.call(item));
            assert_eq!(outcome(py, result), "None", "{container}");
            let expected = format!("(xs := {container}, xs.append(2), list(xs))[2]");
            let items = eval(&globals, "list").unwrap().call1((xs,));
            assert_eq!(
                outcome(py, items),
                outcome(py, eval(&globals, &expected)),
                "{container}"
            );
        }
        let result = list::Append::load(py.None().into_bound(py)).map(|_| py.None().into_bound(py));
        assert_eq!(
            outcome(py, result),
            "raised <class 'AttributeError'> (\"'NoneType' object has no attribute 'append'\",)"
        );
    });
}
