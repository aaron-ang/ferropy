use crate::{Exception, ExceptionKind, PyDict, PyInt, PyList, PyTuple, Value, raise};

use super::{Arguments, Bound, Kind, Parameter};

const PARAMETERS: [Parameter; 3] = [
    Parameter::new("a", Kind::PositionalOnly, true),
    Parameter::new("b", Kind::Positional, true),
    Parameter::new("c", Kind::KeywordOnly, true),
];

const COLLECTING: [Parameter; 4] = [
    Parameter::new("a", Kind::PositionalOnly, true),
    Parameter::new("rest", Kind::Variadic, false),
    Parameter::new("c", Kind::KeywordOnly, false),
    Parameter::new("named", Kind::Keywords, false),
];

fn int(value: i64) -> Value {
    Value::Int(PyInt::from(value))
}

fn entries(names: &[&str]) -> PyDict {
    let pairs = names
        .iter()
        .map(|name| (Value::Str((*name).to_owned()), int(1)))
        .collect();
    PyDict::from_pairs(pairs).unwrap()
}

fn arguments(positional: &[i64], names: &[&str]) -> Arguments {
    let mut arguments = Arguments::new("m.f");
    for &value in positional {
        arguments.push(int(value));
    }
    arguments.unpack(&entries(names)).unwrap();
    arguments
}

fn fail(positional: &[i64], names: &[&str], given: [bool; 3], leading: usize) -> Exception {
    arguments(positional, names)
        .bind("f", &PARAMETERS, &given, leading)
        .unwrap_err()
}

fn shown(bound: &mut Bound, index: usize) -> Option<String> {
    bound.take(index).map(|value| value.repr().unwrap())
}

#[test]
fn errors_name_the_arguments() {
    assert_eq!(
        fail(&[], &["x"], [true, true, true], 2),
        raise!(TypeError, "f() got an unexpected keyword argument 'x'")
    );
    assert_eq!(
        fail(&[], &["x"], [false, false, false], 0),
        raise!(TypeError, "f() got an unexpected keyword argument 'x'")
    );
    assert_eq!(
        fail(&[], &["x", "a"], [true, true, true], 2),
        raise!(
            TypeError,
            "f() got some positional-only arguments passed as keyword arguments: 'a'"
        )
    );
    assert_eq!(
        fail(&[], &["b"], [true, true, true], 2),
        raise!(TypeError, "f() got multiple values for argument 'b'")
    );
    assert_eq!(
        fail(&[1, 2], &[], [false, true, false], 0),
        raise!(TypeError, "f() got multiple values for argument 'b'")
    );
    assert_eq!(
        fail(&[1, 2], &[], [true, false, true], 1),
        raise!(
            TypeError,
            "f() takes 2 positional arguments but 3 were given"
        )
    );
    assert_eq!(
        fail(&[], &[], [false, false, false], 0),
        raise!(
            TypeError,
            "f() missing 2 required positional arguments: 'a' and 'b'"
        )
    );
    assert_eq!(
        fail(&[], &["b"], [true, false, false], 1),
        raise!(
            TypeError,
            "f() missing 1 required keyword-only argument: 'c'"
        )
    );
    assert_eq!(
        arguments(&[], &["b"]).named(&["b"]).unwrap_err(),
        raise!(
            TypeError,
            "m.f got multiple values for keyword argument 'b'"
        )
    );
}

#[test]
fn rejects_values_that_do_not_unpack() {
    let mut arguments = Arguments::new("m.f");
    assert!(arguments.extend(int(1)).is_err());
    let mapping = PyDict::from_pairs(vec![(int(1), int(2))]).unwrap();
    assert_eq!(
        arguments.unpack(&mapping).unwrap_err(),
        raise!(TypeError, "keywords must be strings")
    );
}

#[test]
fn collects_what_no_parameter_takes() {
    let mut given = arguments(&[1], &["a", "c", "x"]);
    given
        .extend(Value::Tuple(PyTuple::new(vec![int(2), int(3)])))
        .unwrap();
    given.keyword("y", int(4)).unwrap();
    let mut bound = given.bind("f", &COLLECTING, &[false; 4], 0).unwrap();
    assert_eq!(shown(&mut bound, 0).as_deref(), Some("1"));
    assert_eq!(shown(&mut bound, 1).as_deref(), Some("(2, 3)"));
    assert_eq!(shown(&mut bound, 2).as_deref(), Some("1"));
    assert_eq!(
        shown(&mut bound, 3).as_deref(),
        Some("{'a': 1, 'x': 1, 'y': 4}")
    );

    let mut bound = Arguments::new("m.f")
        .bind("f", &COLLECTING, &[true, false, false, false], 1)
        .unwrap();
    assert_eq!(shown(&mut bound, 0), None);
    assert_eq!(shown(&mut bound, 1).as_deref(), Some("()"));
    assert_eq!(shown(&mut bound, 2), None);
    assert_eq!(shown(&mut bound, 3).as_deref(), Some("{}"));
}

#[test]
fn an_object_with_repeated_or_non_string_keys_raises() {
    let repeated = vec![Value::Str("a".into()), Value::Str("a".into())];
    for keys in [repeated, vec![int(1)]] {
        let error = Arguments::new("m.f")
            .unpack_object(PyList::new(keys), Ok)
            .unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::TypeError);
    }
}
