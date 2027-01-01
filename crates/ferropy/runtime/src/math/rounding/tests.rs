use std::ops::Deref;

use crate::{
    Complex64, Description, ExceptionKind, Instance, Object, PyInt, PyNumber, Result, Value, float,
};

use super::{ceil, ceil_value, floor, floor_value, trunc, trunc_value};

static FLOORED: Description = Description {
    name: "Floored",
    module: "rounding",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

// A class whose `__floor__` gives a fixed value, and which has no `__trunc__`.
#[derive(Default)]
struct Floored {
    result: i64,
}

impl Instance for Floored {
    const CLASS: &'static Description = &FLOORED;

    fn floor(object: &Object<Self>) -> Result<Option<Value>> {
        Ok(Some(Value::Int(PyInt::from(object.deref().result))))
    }
}

fn int_of(value: &Value) -> PyInt {
    match value {
        Value::Int(n) => n.clone(),
        _ => panic!("expected an int"),
    }
}

fn floored(result: i64) -> Value {
    Value::Object(Object::new(Floored { result }).into())
}

#[test]
fn floor_and_ceil_round_towards_the_right_side() {
    assert_eq!(floor(PyNumber::Float(-2.5)).unwrap(), PyInt::from(-3));
    assert_eq!(ceil(PyNumber::Float(-2.5)).unwrap(), PyInt::from(-2));
    assert_eq!(trunc(PyNumber::Float(-2.5)).unwrap(), PyInt::from(-2));
}

#[test]
fn floor_of_a_large_float_is_exact() {
    let exact = float::truncate(1e30).unwrap();
    assert_eq!(floor(PyNumber::Float(1e30)).unwrap(), exact);
}

#[test]
fn floor_of_nan_and_infinity_raises_like_cpython() {
    assert_eq!(
        floor(PyNumber::Float(f64::NAN)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        ceil(PyNumber::Float(f64::INFINITY)).unwrap_err().kind(),
        ExceptionKind::OverflowError
    );
}

#[test]
fn trunc_of_a_complex_is_a_type_error() {
    let error = trunc(PyNumber::Complex(Complex64::new(1.0, 0.0))).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(
        error.message(),
        "type complex doesn't define __trunc__ method"
    );
}

#[test]
fn floor_value_uses_the_object_hook_first() {
    assert_eq!(int_of(&floor_value(&floored(7)).unwrap()), PyInt::from(7));
    assert_eq!(
        int_of(&floor_value(&Value::Float(2.5)).unwrap()),
        PyInt::from(2)
    );
}

#[test]
fn ceil_value_of_a_bool_is_the_bool_as_an_int() {
    assert_eq!(
        int_of(&ceil_value(&Value::Bool(true)).unwrap()),
        PyInt::from(1)
    );
}

#[test]
fn trunc_value_refuses_an_object_without_the_hook() {
    let error = trunc_value(&floored(1)).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    let error = trunc_value(&Value::Str("x".to_owned())).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
}
