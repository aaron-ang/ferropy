use std::ops::Deref;

use crate::{
    Description, ExceptionKind, Instance, Object, PyInt, PyNumber, Result, Value, conversion::Real,
    raise,
};

static NUMERIC: Description = Description {
    name: "Numeric",
    module: "conversion",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

// A class whose hooks give what a test sets, or raise when `fails` is set.
#[derive(Default)]
struct Numeric {
    as_float: Option<PyNumber>,
    as_index: Option<PyInt>,
    fails: bool,
}

impl Instance for Numeric {
    const CLASS: &'static Description = &NUMERIC;

    fn float(object: &Object<Self>) -> Result<Option<PyNumber>> {
        if object.deref().fails {
            return Err(raise!(ValueError, "float hook failed"));
        }
        Ok(object.as_float.clone())
    }

    fn index(object: &Object<Self>) -> Result<Option<PyInt>> {
        Ok(object.as_index.clone())
    }
}

fn object(numeric: Numeric) -> Value {
    Value::Object(Object::new(numeric).into())
}

fn int(n: i64) -> PyInt {
    PyInt::from(n)
}

#[test]
fn a_float_is_real_and_has_no_integer_form() {
    assert_eq!(Real::real(&1.5_f64).unwrap(), 1.5);
    assert_eq!(
        Real::whole(&1.5_f64).unwrap_err().kind(),
        ExceptionKind::TypeError
    );
    assert_eq!(Real::int(&1.5_f64), None);
}

#[test]
fn a_bool_and_an_int_are_both_real_and_whole() {
    assert_eq!(Real::real(&true).unwrap(), 1.0);
    assert_eq!(Real::whole(&false).unwrap(), int(0));
    assert_eq!(Real::int(&true), Some(int(1)));
    assert_eq!(Real::real(&int(-3)).unwrap(), -3.0);
    assert_eq!(Real::whole(&int(-3)).unwrap(), int(-3));
    assert_eq!(Real::int(&int(-3)), Some(int(-3)));
}

#[test]
fn a_big_int_overflows_as_a_real_but_is_still_whole() {
    let big = PyInt::from(num_bigint::BigInt::from(10).pow(400));
    assert_eq!(
        Real::real(&big).unwrap_err().kind(),
        ExceptionKind::OverflowError
    );
    assert_eq!(Real::whole(&big).unwrap(), big);
    assert_eq!(Real::int(&big), Some(big));
}

#[test]
fn a_complex_number_is_not_real() {
    let z = PyNumber::Complex(num_complex::Complex64::new(1.0, 2.0));
    let error = Real::real(&z).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(error.message(), "must be real number, not complex");
    assert_eq!(
        Real::whole(&z).unwrap_err().kind(),
        ExceptionKind::TypeError
    );
    assert_eq!(Real::int(&z), None);
}

#[test]
fn a_number_converts_as_its_kind_allows() {
    assert_eq!(Real::real(&PyNumber::Float(2.5)).unwrap(), 2.5);
    assert_eq!(Real::whole(&PyNumber::Bool(true)).unwrap(), int(1));
    assert_eq!(Real::int(&PyNumber::Float(2.5)), None);
    assert_eq!(
        Real::whole(&PyNumber::Float(2.5)).unwrap_err().kind(),
        ExceptionKind::TypeError
    );
}

#[test]
fn a_value_that_is_not_a_number_is_not_real() {
    let error = Real::real(&Value::Str("1.5".into())).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(error.message(), "must be real number, not str");
    let error = Real::whole(&Value::None).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(Real::int(&Value::None), None);
}

#[test]
fn a_float_hook_is_preferred_to_an_index_hook() {
    let value = object(Numeric {
        as_float: Some(PyNumber::Float(0.25)),
        as_index: Some(int(7)),
        fails: false,
    });
    assert_eq!(Real::real(&value).unwrap(), 0.25);
    assert_eq!(Real::whole(&value).unwrap(), int(7));
    assert_eq!(Real::int(&value), None);
}

#[test]
fn an_index_hook_converts_when_there_is_no_float_hook() {
    let value = object(Numeric {
        as_index: Some(int(-4)),
        ..Numeric::default()
    });
    assert_eq!(Real::real(&value).unwrap(), -4.0);
    assert_eq!(Real::whole(&value).unwrap(), int(-4));
}

#[test]
fn a_float_hook_must_return_a_float() {
    let value = object(Numeric {
        as_float: Some(PyNumber::Int(int(1))),
        ..Numeric::default()
    });
    let error = Real::real(&value).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(error.message(), "__float__ returned non-float (type int)");
}

#[test]
fn an_object_without_either_hook_is_not_real_or_whole() {
    let value = object(Numeric::default());
    let error = Real::real(&value).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(error.message(), "must be real number, not Numeric");
    let error = Real::whole(&value).unwrap_err();
    assert_eq!(
        error.message(),
        "'Numeric' object cannot be interpreted as an integer"
    );
    assert_eq!(Real::int(&value), None);
}

#[test]
fn an_error_from_a_hook_passes_through() {
    let value = object(Numeric {
        fails: true,
        as_index: Some(int(1)),
        ..Numeric::default()
    });
    let error = Real::real(&value).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    assert_eq!(error.message(), "float hook failed");
}
