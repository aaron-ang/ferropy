use crate::{Iterable, PyTuple, Source, Value};

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

#[test]
fn a_tuple_source_is_returned_as_is() {
    let tuple = PyTuple::new(vec![int(1)]);
    let direct = PyTuple::from_source(Source::from(tuple.clone())).unwrap();
    assert!(direct.ptr_eq(&tuple));
    let iterable = Iterable::from(tuple.clone());
    let through = PyTuple::from_source(Source::from(iterable)).unwrap();
    assert!(through.ptr_eq(&tuple));
}
