//! Operations on lists and dicts must give the results and errors that the
//! same expressions give in Python, for exact instances and subclasses.

#![cfg(not(no_python))]

mod support;

use std::ffi::CString;

use pyo3::{
    Bound, IntoPyObject as _, PyAny, PyResult, Python,
    types::{PyAnyMethods as _, PyDict},
};

use ferropy_cpython::{Int, dict, list};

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

fn int<'py>(py: Python<'py>, result: PyResult<Int<'py>>) -> String {
    outcome(py, result.map(|int| int.into_object(py)))
}

#[test]
fn lists_index_like_python() {
    support::python(|py| {
        let globals = objects(py);
        let indexes = [
            "0", "2", "-1", "-3", "3", "-4", "2**40", "-(2**40)", "2**70", "True", "'a'",
        ];
        for container in ["[1, 2, 3]", "Loud([1, 2, 3])"] {
            for index in indexes {
                let xs = eval(&globals, container).unwrap();
                let key = eval(&globals, index).unwrap();
                let expected = outcome(py, eval(&globals, &format!("{container}[{index}]")));
                let result = list::get_item(&xs, &Int::from(key));
                assert_eq!(outcome(py, result), expected, "{container}[{index}]");
                if let Ok(index) = index.parse::<i64>() {
                    let result = list::get_item(&xs, &Int::from(index));
                    assert_eq!(outcome(py, result), expected, "{container}[{index}]");
                }
            }
        }
    });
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

#[test]
fn dicts_like_python() {
    support::python(|py| {
        let globals = objects(py);
        let keys = ["'a'", "'b'", "(1, 2)", "(3, 4)", "()", "None", "[1]"];
        for container in ["{'a': 1, (1, 2): 3}", "Default(a=1)", "Missing(a=1)"] {
            for key in keys {
                let case = |code: &str| code.replace('D', container).replace('K', key);
                let expected = |code: &str| outcome(py, eval(&globals, &case(code)));
                let d = eval(&globals, container).unwrap();
                let k = eval(&globals, key).unwrap();
                let result = dict::get_item(&d, &k);
                assert_eq!(outcome(py, result), expected("D[K]"), "{}", case("D[K]"));
                let get = dict::Get::load(d.clone()).unwrap();
                let result = get.call(k.clone(), None);
                assert_eq!(
                    outcome(py, result),
                    expected("D.get(K)"),
                    "{}",
                    case("D.get(K)")
                );
                let default = 0i64.into_pyobject(py).unwrap().into_any();
                let result = get.call(k.clone(), Some(default));
                let code = "D.get(K, 0)";
                assert_eq!(outcome(py, result), expected(code), "{}", case(code));
                let value = 5i64.into_pyobject(py).unwrap().into_any();
                let result = dict::set_item(&d, k, value).map(|()| d.clone());
                let code = "(d := D, d.__setitem__(K, 5), d)[2]";
                assert_eq!(outcome(py, result), expected(code), "{}", case(code));
            }
        }
    });
}

#[test]
fn len_calls_only_the_builtin_natively() {
    support::python(|py| {
        let globals = objects(py);
        let value = |code: &str| eval(&globals, code).unwrap();
        let len = value("builtins.len");
        let fake = value("fake_len");
        let abs = value("builtins.abs");
        assert_eq!(int(py, list::len(&len, value("[1, 2]"))), "2");
        assert_eq!(int(py, list::len(&len, value("Loud([1])"))), "99");
        assert_eq!(int(py, list::len(&fake, value("[1, 2]"))), "-1");
        assert_eq!(int(py, dict::len(&len, value("{1: 2}"))), "1");
        assert_eq!(int(py, dict::len(&fake, value("{1: 2}"))), "-1");
        assert_eq!(
            int(py, list::len(&abs, value("[1, 2]"))),
            "raised <class 'TypeError'> (\"bad operand type for abs(): 'list'\",)"
        );
        // Rebinding `builtins.len` changes what code loads, not the builtin.
        value("setattr(builtins, 'len', fake_len)");
        assert_eq!(int(py, list::len(&len, value("[1, 2]"))), "2");
        assert_eq!(int(py, list::len(&fake, value("[1, 2]"))), "-1");
    });
}
