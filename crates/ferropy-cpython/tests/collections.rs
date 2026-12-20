//! Operations on lists and dicts must give the results and errors that the
//! same expressions give in Python, for exact instances and subclasses.

#![cfg(not(no_python))]

mod support;

use std::ffi::CString;

use pyo3::{
    Bound, IntoPyObject as _, PyAny, PyResult, Python,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _},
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

// A native list of `[1, 2, 3]`, the third item boxed as an object.
fn numbers(py: Python<'_>) -> list::Numbers<'_, Int<'_>> {
    let three = 3i64.into_pyobject(py).unwrap().into_any();
    list::Numbers::new(vec![Int::from(1), Int::from(2), Int::from(three)])
}

#[test]
fn native_lists_index_like_python() {
    support::python(|py| {
        let globals = objects(py);
        let indexes = [
            "0", "2", "-1", "-3", "3", "-4", "2**40", "-(2**40)", "2**70", "True",
        ];
        for index in indexes {
            let key = Int::from(eval(&globals, index).unwrap());
            let read = format!("[1, 2, 3][{index}]");
            let expected = outcome(py, eval(&globals, &read));
            assert_eq!(int(py, numbers(py).get(py, &key)), expected, "{read}");
            let result = numbers(py).get_shared(py, &key);
            assert_eq!(outcome(py, result), expected, "{read}");
            let item = Int::from(7);
            let mut xs = numbers(py);
            let result = xs.set(py, &key, item).map(|()| xs.share(py));
            let store = format!("(xs := [1, 2, 3], xs.__setitem__({index}, 7), xs)[2]");
            assert_eq!(
                outcome(py, result),
                outcome(py, eval(&globals, &store)),
                "{store}"
            );
        }
    });
}

#[test]
fn native_lists_share_items_once() {
    support::python(|py| {
        let mut xs = list::Numbers::new(vec![Int::from(1000), Int::from(2000)]);
        let first = xs.get_shared(py, &Int::from(0)).unwrap();
        let again = xs.get_shared(py, &Int::from(-2)).unwrap();
        assert!(first.is(&again));
        let mut position = 1;
        let second = xs.next(py, &mut position, true).unwrap().into_object(py);
        let list = xs.share(py);
        assert!(list.is(xs.share(py)));
        assert!(list.get_item(0).unwrap().is(&first));
        assert!(list.get_item(1).unwrap().is(&second));
    });
}

#[test]
fn native_lists_share_a_copy_with_its_slot() {
    support::python(|py| {
        let mut xs = list::Numbers::new(vec![Int::from(1000), Int::from(2000)]);
        let (mut copy, slot) = xs.get_slot(py, &Int::from(-1)).unwrap();
        assert_eq!(slot, 1);
        let object = list::share_item(py, Some(&mut xs), &mut copy, slot);
        assert!(object.is(xs.get_shared(py, &Int::from(1)).unwrap()));
        assert!(copy.into_object(py).is(&object));
        // A store elsewhere keeps the copy native; one into its slot shares it.
        let (mut copy, slot) = xs.get_slot(py, &Int::from(0)).unwrap();
        xs.guard(py, &Int::from(1), &mut copy, slot);
        assert!(copy.is_native());
        xs.guard(py, &Int::from(-2), &mut copy, slot);
        let first = xs.get_shared(py, &Int::from(0)).unwrap();
        assert!(copy.clone().into_object(py).is(&first));
        // With no list, a copy gets its own object.
        let mut own = Int::from(3000);
        let object = list::share_item::<Int>(py, None, &mut own, 0);
        assert!(own.into_object(py).is(&object));
    });
}

#[test]
fn native_lists_share_a_copy_that_a_variable_holds() {
    support::python(|py| {
        let mut xs = list::Numbers::new(vec![Int::from(1000), Int::from(2000)]);
        let (copy, slot) = xs.get_slot(py, &Int::from(1)).unwrap();
        let shared = list::share_held(py, Some(copy.clone()), copy, Some(&mut xs), slot);
        assert!(
            shared
                .clone()
                .into_object(py)
                .is(xs.get_shared(py, &Int::from(1)).unwrap())
        );
        // A variable that already holds an object keeps it.
        let held = list::share_held::<Int>(py, Some(shared.clone()), Int::from(2000), None, 0);
        assert!(held.into_object(py).is(shared.into_object(py)));
    });
}

#[test]
fn native_lists_copy_a_constant_tuples_items() {
    support::python(|py| {
        let globals = objects(py);
        let constant = eval(&globals, "(1000, 2.5)").unwrap();
        let mut xs = list::Numbers::<Int>::copy(&constant).unwrap();
        let first = xs.get_shared(py, &Int::from(0)).unwrap();
        assert!(first.is(constant.get_item(0).unwrap()));
        let list = xs.share(py);
        assert!(list.get_item(1).unwrap().is(constant.get_item(1).unwrap()));
    });
}

#[test]
fn native_lists_step_through_changes() {
    support::python(|py| {
        let globals = objects(py);
        let mut xs = numbers(py);
        let mut position = 0;
        let mut seen = Vec::new();
        while let Some(item) = xs.next(py, &mut position, false) {
            let item = item.into_object(py).extract::<i64>().unwrap();
            seen.push(item);
            match item {
                1 => {
                    xs.append(py, Int::from(4)).unwrap();
                }
                // Code that takes the list as an object changes it.
                2 => {
                    let list = xs.share(py);
                    globals.set_item("xs", list).unwrap();
                    eval(&globals, "xs.append(5)").unwrap();
                }
                _ => {}
            }
        }
        assert_eq!(seen, [1, 2, 3, 4, 5]);
    });
}

#[test]
fn native_lists_measure_with_the_builtin_only() {
    support::python(|py| {
        let globals = objects(py);
        let value = |code: &str| eval(&globals, code).unwrap();
        let mut xs = numbers(py);
        assert_eq!(int(py, xs.len(&value("builtins.len"))), "3");
        assert!(xs.truthy().unwrap());
        assert_eq!(int(py, xs.len(&value("fake_len"))), "-1");
        assert_eq!(int(py, xs.len(&value("builtins.len"))), "3");
        let empty = list::Numbers::<Int>::new(Vec::new());
        assert!(!empty.truthy().unwrap());
    });
}
