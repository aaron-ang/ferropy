use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{PyDict, PyInt, PyList, PyTuple, Python, Value};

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
fn unhashable_keys_name_their_type_from_3_14() {
    let key = || tuple(vec![Value::List(PyList::new(vec![]))]);
    let old = PyDict::new(Python::V3_13).set(key(), tuple(vec![]));
    assert_eq!(
        old.unwrap_err().to_string(),
        "TypeError: unhashable type: 'list'"
    );
    let new = PyDict::new(Python::V3_14).contains(&key());
    assert_eq!(
        new.unwrap_err().to_string(),
        "TypeError: cannot use 'tuple' as a dict key (unhashable type: 'list')"
    );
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
