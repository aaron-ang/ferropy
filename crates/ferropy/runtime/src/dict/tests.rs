use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{PyInt, PyTuple, Value};

use super::Key;

fn tuple(values: Vec<Value>) -> Value {
    Value::Tuple(PyTuple::new(values))
}

fn hash(value: Value) -> u64 {
    let mut state = DefaultHasher::new();
    Key::new(value).expect("hashable").hash(&mut state);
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
