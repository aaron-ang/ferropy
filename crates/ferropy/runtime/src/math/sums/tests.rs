use crate::{ExceptionKind, PyInt, Python, Source, Value};

use super::{fsum, prod, sumprod};

fn float(x: f64) -> Value {
    Value::Float(x)
}

fn int(n: i64) -> Value {
    Value::Int(PyInt::from(n))
}

// The payload of a value the test expects to be a float or an int.
fn float_of(value: &Value) -> f64 {
    match value {
        Value::Float(f) => *f,
        _ => panic!("expected a float"),
    }
}

fn int_of(value: &Value) -> PyInt {
    match value {
        Value::Int(n) => n.clone(),
        _ => panic!("expected an int"),
    }
}

#[test]
fn fsum_rounds_the_exact_total_once() {
    let tenths = Source::values(vec![float(0.1); 10]);
    assert_eq!(fsum(tenths).unwrap(), 1.0);
    let cancel = Source::values(vec![float(1e100), float(1.0), float(-1e100)]);
    assert_eq!(fsum(cancel).unwrap(), 1.0);
}

#[test]
fn fsum_of_no_values_is_zero() {
    assert_eq!(fsum(Source::values(Vec::new())).unwrap(), 0.0);
}

#[test]
fn fsum_of_opposite_infinities_raises_value_error() {
    let error = fsum(Source::values(vec![
        float(f64::INFINITY),
        float(f64::NEG_INFINITY),
    ]))
    .unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    assert_eq!(error.message(), "-inf + inf in fsum");
}

#[test]
fn fsum_keeps_a_special_value_without_overflow_error() {
    assert_eq!(
        fsum(Source::values(vec![float(1.0), float(f64::INFINITY)])).unwrap(),
        f64::INFINITY
    );
    assert!(
        fsum(Source::values(vec![float(f64::NAN), float(1.0)]))
            .unwrap()
            .is_nan()
    );
}

#[test]
fn fsum_of_finite_values_that_overflow_raises_overflow_error() {
    let error = fsum(Source::values(vec![float(f64::MAX), float(f64::MAX)])).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::OverflowError);
}

#[test]
fn sumprod_of_integers_is_an_integer() {
    let p = Source::values(vec![int(1), int(2)]);
    let q = Source::values(vec![int(3), int(4)]);
    assert_eq!(
        int_of(&sumprod(p, q, Python::V3_14).unwrap()),
        PyInt::from(11)
    );
}

#[test]
fn sumprod_of_floats_is_a_float() {
    let p = Source::values(vec![float(1.5), float(2.0)]);
    let q = Source::values(vec![float(2.0), float(0.25)]);
    assert_eq!(float_of(&sumprod(p, q, Python::V3_14).unwrap()), 3.5);
}

#[test]
fn sumprod_of_inputs_of_different_lengths_raises_value_error() {
    let p = Source::values(vec![int(1)]);
    let q = Source::values(vec![int(1), int(2)]);
    let error = sumprod(p, q, Python::V3_14).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    assert_eq!(error.message(), "Inputs are not the same length");
}

#[test]
fn prod_multiplies_with_a_start() {
    let values = Source::values(vec![int(2), int(3), int(4)]);
    assert_eq!(
        int_of(&prod(values, None, Python::V3_14).unwrap()),
        PyInt::from(24)
    );
    let values = Source::values(vec![int(2), int(3)]);
    assert_eq!(
        int_of(&prod(values, Some(int(5)), Python::V3_14).unwrap()),
        PyInt::from(30)
    );
}

#[test]
fn prod_of_no_values_is_one() {
    assert_eq!(
        int_of(&prod(Source::values(Vec::new()), None, Python::V3_14).unwrap()),
        PyInt::from(1)
    );
}
