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
