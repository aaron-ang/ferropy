use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{PyDict, PyInt, PyList, PyTuple, Python, Value, View};

use super::Key;

fn tuple(values: Vec<Value>) -> Value {
    Value::Tuple(PyTuple::new(values))
}

fn hash(value: Value) -> u64 {
    let mut state = DefaultHasher::new();
    Key::checked(value).expect("hashable").hash(&mut state);
    state.finish()
}

#[test]
fn tuple_shapes_hash_apart() {
    let one = || Value::Int(PyInt::from(1_i64));
    let two = || Value::Int(PyInt::from(2_i64));
    assert_ne!(
        hash(tuple(vec![tuple(vec![one()]), two()])),
        hash(tuple(vec![tuple(vec![one(), two()])])),
    );
    assert_ne!(
        hash(tuple(vec![tuple(vec![tuple(vec![])])])),
        hash(tuple(vec![tuple(vec![]), tuple(vec![])])),
    );
}

#[test]
fn unhashable_keys_name_their_type() {
    let key = || tuple(vec![Value::List(PyList::new(vec![]))]);
    let message = "TypeError: cannot use 'tuple' as a dict key (unhashable type: 'list')";
    let stored = PyDict::new(Python::V3_13).set(key(), tuple(vec![]));
    assert_eq!(stored.unwrap_err().to_string(), message);
    let found = PyDict::new(Python::V3_14).contains(&key());
    assert_eq!(found.unwrap_err().to_string(), message);
}

fn int(n: i64) -> Value {
    Value::Int(PyInt::from(n))
}

#[test]
fn deleted_entries_leave_no_trace_in_repr_or_equality() {
    let dict =
        PyDict::from_pairs((0..4).map(|n| (int(n), int(n))).collect(), Python::V3_14).unwrap();
    dict.delete(int(0)).unwrap();
    dict.delete(int(2)).unwrap();
    assert_eq!(dict.to_str(Python::V3_14).unwrap(), "{1: 1, 3: 3}");
    let other =
        PyDict::from_pairs(vec![(int(3), int(3)), (int(1), int(1))], Python::V3_14).unwrap();
    assert!(dict.equals(&other).unwrap());
    other.set(int(1), int(5)).unwrap();
    assert!(!dict.equals(&other).unwrap());
}

fn numbers(n: i64) -> PyDict {
    PyDict::from_pairs((0..n).map(|n| (int(n), int(n))).collect(), Python::V3_14).unwrap()
}

const CHANGED: &str = "RuntimeError: dictionary keys changed during iteration";

#[test]
fn a_change_of_keys_ends_iteration_even_at_the_same_size() {
    let dict = numbers(3);
    let mut iter = dict.view(View::Keys);
    dict.delete(int(0)).unwrap();
    dict.set(int(0), int(0)).unwrap();
    assert_eq!(iter.next().unwrap().unwrap_err().to_string(), CHANGED);
    for view in [View::Keys, View::Values, View::Items] {
        let dict = numbers(3);
        let mut iter = dict.view(view);
        iter.next().unwrap().unwrap();
        dict.delete(int(0)).unwrap();
        dict.set(int(10), int(10)).unwrap();
        assert_eq!(iter.next().unwrap().unwrap_err().to_string(), CHANGED);
        assert_eq!(iter.next().unwrap().unwrap_err().to_string(), CHANGED);
    }
}

#[test]
fn a_change_at_the_last_entry_raises_at_the_next_step() {
    let dict = numbers(2);
    let mut iter = dict.view(View::Keys);
    iter.next().unwrap().unwrap();
    iter.next().unwrap().unwrap();
    dict.delete(int(1)).unwrap();
    dict.set(int(1), int(1)).unwrap();
    assert_eq!(iter.next().unwrap().unwrap_err().to_string(), CHANGED);
}

#[test]
fn replacing_values_and_ended_iterations_raise_nothing() {
    let dict = numbers(3);
    let mut iter = dict.view(View::Items);
    for n in 0..3 {
        iter.next().unwrap().unwrap();
        dict.set(int(n), int(n + 10)).unwrap();
    }
    assert!(iter.next().is_none());
    dict.set(int(5), int(5)).unwrap();
    assert!(iter.next().is_none());
    assert_eq!(
        dict.to_str(Python::V3_14).unwrap(),
        "{0: 10, 1: 11, 2: 12, 5: 5}"
    );
}

#[test]
fn removals_keep_insertion_order() {
    let dict = numbers(8);
    for n in [0, 2, 3, 4, 6] {
        dict.delete(int(n)).unwrap();
    }
    dict.set(int(0), int(0)).unwrap();
    assert_eq!(
        dict.to_str(Python::V3_14).unwrap(),
        "{1: 1, 5: 5, 7: 7, 0: 0}"
    );
    for n in [1, 5, 7, 0] {
        assert_eq!(
            dict.get(int(n)).unwrap().repr(Python::V3_14).unwrap(),
            n.to_string()
        );
    }
    for n in [1, 5, 7, 0] {
        dict.delete(int(n)).unwrap();
    }
    assert_eq!(dict.to_str(Python::V3_14).unwrap(), "{}");
    dict.set(int(9), int(9)).unwrap();
    assert_eq!(dict.to_str(Python::V3_14).unwrap(), "{9: 9}");
}
