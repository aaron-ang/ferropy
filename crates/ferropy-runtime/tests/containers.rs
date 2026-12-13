use ferropy_runtime::{Complex64, PyDict, PyInt, PyList, PyNumber, PyTuple, Python, Value, View};

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

fn class(error: &ferropy_runtime::RuntimeError) -> String {
    error.to_string().split(':').next().unwrap().to_owned()
}

#[test]
fn repr_matches_cpython() {
    let tuple = PyTuple::new(vec![int(1), Value::Str("a".into())]);
    let list = PyList::new(vec![
        int(1),
        Value::Float(2.5),
        Value::Bool(true),
        Value::Str("x".into()),
        Value::None,
        Value::Tuple(tuple),
        Value::List(PyList::default()),
        Value::Dict(PyDict::new()),
    ]);
    assert_eq!(
        list.to_str().unwrap(),
        "[1, 2.5, True, 'x', None, (1, 'a'), [], {}]"
    );
    assert_eq!(PyTuple::new(vec![int(1)]).to_str().unwrap(), "(1,)");
    assert_eq!(PyTuple::new(vec![]).to_str().unwrap(), "()");
    let floats = PyList::new(vec![
        Value::Float(-0.0),
        Value::Float(f64::INFINITY),
        Value::Float(f64::NAN),
        Value::Float(1e16),
        Value::Complex(Complex64::new(0.0, 2.0)),
        Value::Complex(Complex64::new(1.0, -0.0)),
    ]);
    assert_eq!(
        floats.to_str().unwrap(),
        "[-0.0, inf, nan, 1e+16, 2j, (1-0j)]"
    );
}

#[test]
fn lists_alias_and_report_index_errors() {
    let list = PyList::new(vec![int(1), int(2)]);
    let alias = list.clone();
    alias.append(int(3));
    alias.set(&(-1).into(), int(4)).unwrap();
    assert_eq!(list.to_str().unwrap(), "[1, 2, 4]");
    assert_eq!(list.get(&(-3).into()).unwrap(), int(1));
    for index in [3, -4, i64::MAX, i64::MIN] {
        assert_eq!(class(&list.get(&index.into()).unwrap_err()), "IndexError");
    }
    assert_eq!(list.pop(Some(&0.into())).unwrap(), int(1));
    assert_eq!(list.pop(None).unwrap(), int(4));
    list.pop(None).unwrap();
    assert_eq!(class(&list.pop(None).unwrap_err()), "IndexError");
    assert_eq!(list.length(), PyInt::from(0));
}

#[test]
fn equality_follows_python() {
    let a = PyList::new(vec![int(1), Value::Float(2.0), Value::Bool(true)]);
    let b = PyList::new(vec![Value::Float(1.0), int(2), int(1)]);
    assert_eq!(a, b);
    assert!(a.contains(&Value::Bool(true)).unwrap());
    let nan = PyList::new(vec![Value::Float(f64::NAN)]);
    assert_eq!(nan, nan.clone());
    assert_ne!(nan, PyList::new(vec![Value::Float(f64::NAN)]));
}

#[test]
fn dict_keys_collide_across_numeric_kinds() {
    let dict = PyDict::from_pairs(vec![
        (int(1), Value::Str("a".into())),
        (Value::Bool(true), Value::Str("b".into())),
        (Value::Float(1.0), Value::Str("c".into())),
        (
            Value::Complex(Complex64::new(1.0, 0.0)),
            Value::Str("d".into()),
        ),
    ])
    .unwrap();
    assert_eq!(dict.to_str().unwrap(), "{1: 'd'}");
    let key = PyTuple::new(vec![int(1), int(2)]);
    dict.set(Value::Tuple(key), Value::List(PyList::default()))
        .unwrap();
    assert_eq!(dict.to_str().unwrap(), "{1: 'd', (1, 2): []}");
    let error = dict.get(Value::Str("word".into())).unwrap_err();
    assert_eq!(error.to_string(), "KeyError: 'word'");
    let error = dict
        .set(Value::List(PyList::default()), int(0))
        .unwrap_err();
    assert_eq!(error.to_string(), "TypeError: unhashable type: 'list'");
    assert_eq!(dict.get_or(Value::Float(2.0), int(7)).unwrap(), int(7));
}

#[test]
fn dict_iteration_detects_size_changes() {
    let dict = PyDict::from_pairs(vec![(int(1), int(2)), (int(3), int(4))]).unwrap();
    let mut items = dict.view(View::Items);
    assert_eq!(items.next().unwrap().unwrap().to_str().unwrap(), "(1, 2)");
    dict.set(int(1), int(5)).unwrap();
    assert_eq!(items.next().unwrap().unwrap().to_str().unwrap(), "(3, 4)");
    dict.set(int(6), int(7)).unwrap();
    let error = items.next().unwrap().unwrap_err();
    assert_eq!(class(&error), "RuntimeError");
}

#[test]
fn tuples_unpack_exactly() {
    let tuple = PyTuple::new(vec![int(1), int(2), int(3)]);
    let [a, _, c] = tuple.unpack(Python::V3_12).unwrap();
    assert_eq!((a, c), (int(1), int(3)));
    // Python 3.14 added the length of a sized container to this message.
    for (python, message) in [
        (Python::V3_13, "(expected 2)"),
        (Python::V3_14, "(expected 2, got 3)"),
    ] {
        let error = tuple.unpack::<2>(python).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("ValueError: too many values to unpack {message}")
        );
    }
}

#[test]
fn unboxing_checks_the_kind() {
    assert_eq!(class(&int(1).string().unwrap_err()), "TypeError");
    assert!(Value::Bool(true).number().is_ok());
}

#[test]
fn values_unpack_tuples_and_lists() {
    let python = Python::V3_14;
    let [a, b] = Value::List(PyList::new(vec![int(1), int(2)]))
        .unpack(python)
        .unwrap();
    assert_eq!((a, b), (int(1), int(2)));
    let error = Value::List(PyList::new(vec![int(1)]))
        .unpack::<2>(python)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "ValueError: not enough values to unpack (expected 2, got 1)"
    );
    let [a, b] = Value::Str("ab".into()).unpack(python).unwrap();
    assert_eq!((a, b), (Value::Str("a".into()), Value::Str("b".into())));
    // Strings are not counted, even on Python 3.14.
    let error = Value::Str("abc".into()).unpack::<2>(python).unwrap_err();
    assert_eq!(
        error.to_string(),
        "ValueError: too many values to unpack (expected 2)"
    );
    let dict = PyDict::from_pairs(vec![(int(1), int(10)), (int(2), int(20))]).unwrap();
    let [a, b] = Value::Dict(dict).unpack(python).unwrap();
    assert_eq!((a, b), (int(1), int(2)));
    let error = int(1).unpack::<2>(python).unwrap_err();
    assert_eq!(
        error.to_string(),
        "TypeError: cannot unpack non-iterable int object"
    );
}

#[test]
fn truthiness_follows_python() {
    for (value, truth) in [
        (PyNumber::from(false), false),
        (PyNumber::from(PyInt::from(0)), false),
        (PyNumber::from(PyInt::from(-3)), true),
        (PyNumber::from(-0.0), false),
        (PyNumber::from(f64::NAN), true),
        (PyNumber::from(Complex64::new(0.0, 0.0)), false),
        (PyNumber::from(Complex64::new(0.0, 1.0)), true),
    ] {
        assert_eq!(value.truth(), truth, "{value}");
    }
}

#[test]
fn self_containing_containers_repr_once() {
    let list = PyList::new(vec![int(1)]);
    list.append(Value::List(list.clone()));
    assert_eq!(list.to_str().unwrap(), "[1, [...]]");
    let dict = PyDict::new();
    dict.set(int(1), Value::Dict(dict.clone())).unwrap();
    assert_eq!(dict.to_str().unwrap(), "{1: {...}}");
    // The guard only covers the container being formatted.
    let inner = PyList::new(vec![int(2)]);
    let outer = PyList::new(vec![Value::List(inner.clone()), Value::List(inner)]);
    assert_eq!(outer.to_str().unwrap(), "[[2], [2]]");
}

#[test]
fn list_iteration_observes_mutation() {
    let list = PyList::new(vec![int(1), int(2)]);
    let mut seen = Vec::new();
    for item in list.clone() {
        if seen.is_empty() {
            list.append(int(3));
        }
        seen.push(item.to_str().unwrap());
    }
    assert_eq!(seen, ["1", "2", "3"]);
    let mut items = list.clone().into_iter();
    while items.next().is_some() {}
    list.append(int(4));
    assert!(items.next().is_none());
    let tuple = PyTuple::new(vec![int(4), int(5)]);
    let items = tuple.into_iter().map(|v| v.to_str().unwrap());
    assert_eq!(items.collect::<Vec<_>>(), ["4", "5"]);
}
