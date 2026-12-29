use crate::{ExceptionKind, PyBytes, PyList, Python, Source, Value, identity};

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

#[test]
fn a_str_or_bytes_start_is_rejected_before_iterating() {
    let error = Source::values(Vec::new())
        .sum(Value::Str(String::new()), Python::V3_14)
        .unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    let error = Source::values(Vec::new())
        .sum(Value::Bytes(PyBytes::default()), Python::V3_14)
        .unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
}

#[test]
fn a_list_start_rejects_an_item_that_is_not_a_list() {
    let start = PyList::new(Vec::new());
    let error = Source::values(vec![int(1)])
        .sum(Value::List(start), Python::V3_14)
        .unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
}

#[test]
fn an_empty_sum_of_a_float_start_is_a_new_object() {
    // `sum` returns a new float even when no item was added. A NaN that
    // `float` tagged is the start, and the total must not be that object.
    let start = crate::fresh(f64::NAN);
    for python in [Python::V3_11, Python::V3_14] {
        let total = Source::values(Vec::new())
            .sum(Value::Float(start), python)
            .unwrap();
        let Value::Float(total) = total else {
            panic!("a float start gives a float");
        };
        assert!(!identity::same(total, start));
    }
}
