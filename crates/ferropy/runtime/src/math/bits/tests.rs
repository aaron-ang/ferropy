use crate::{ExceptionKind, PyInt, PyTuple, Value};

use super::{frexp, isclose, ldexp, modf, nextafter, ulp};

fn int(n: i64) -> PyInt {
    PyInt::from(n)
}

fn pair(tuple: PyTuple) -> (Value, Value) {
    let items: Vec<Value> = tuple.into_iter().collect();
    let [first, second]: [Value; 2] = items.try_into().unwrap();
    (first, second)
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
fn frexp_splits_into_mantissa_and_exponent() {
    let (mantissa, exponent) = pair(frexp(8.0).unwrap());
    assert_eq!(float_of(&mantissa), 0.5);
    assert_eq!(int_of(&exponent), int(4));
    let (mantissa, exponent) = pair(frexp(-0.0).unwrap());
    assert!(float_of(&mantissa).is_sign_negative() && float_of(&mantissa) == 0.0);
    assert_eq!(int_of(&exponent), int(0));
}

#[test]
fn frexp_of_a_special_value_keeps_it_with_exponent_zero() {
    let (mantissa, exponent) = pair(frexp(f64::INFINITY).unwrap());
    assert_eq!(float_of(&mantissa), f64::INFINITY);
    assert_eq!(int_of(&exponent), int(0));
    let (mantissa, _) = pair(frexp(f64::NAN).unwrap());
    assert!(float_of(&mantissa).is_nan());
}

#[test]
fn modf_gives_the_fraction_and_the_integer_part() {
    let (fraction, whole) = pair(modf(-2.5).unwrap());
    assert_eq!(float_of(&fraction), -0.5);
    assert_eq!(float_of(&whole), -2.0);
    let (fraction, whole) = pair(modf(f64::NEG_INFINITY).unwrap());
    assert!(float_of(&fraction).is_sign_negative() && float_of(&fraction) == 0.0);
    assert_eq!(float_of(&whole), f64::NEG_INFINITY);
}

#[test]
fn ldexp_scales_by_a_power_of_two() {
    assert_eq!(ldexp(1.5, &int(3)).unwrap(), 12.0);
    assert_eq!(ldexp(1.0, &int(-1074)).unwrap(), f64::from_bits(1));
    assert_eq!(ldexp(1.0, &int(-2000)).unwrap(), 0.0);
    assert_eq!(ldexp(f64::INFINITY, &int(5)).unwrap(), f64::INFINITY);
}

#[test]
fn ldexp_overflow_raises() {
    assert_eq!(
        ldexp(1.0, &int(2000)).unwrap_err().kind(),
        ExceptionKind::OverflowError
    );
}

#[test]
fn nextafter_steps_towards_the_target() {
    assert_eq!(nextafter(1.0, 2.0, None).unwrap(), 1.0 + f64::EPSILON);
    assert_eq!(nextafter(0.0, -1.0, None).unwrap(), -f64::from_bits(1));
    assert_eq!(nextafter(1.0, 1.0, None).unwrap(), 1.0);
    assert_eq!(nextafter(1.0, 2.0, Some(&int(0))).unwrap(), 1.0);
    assert_eq!(
        nextafter(1.0, 2.0, Some(&int(2))).unwrap(),
        1.0 + 2.0 * f64::EPSILON
    );
    let zero = nextafter(0.0, -0.0, Some(&int(1))).unwrap();
    assert_eq!(zero.to_bits(), (-0.0_f64).to_bits());
}

#[test]
fn nextafter_rejects_negative_steps() {
    assert_eq!(
        nextafter(1.0, 2.0, Some(&int(-1))).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
}

#[test]
fn ulp_is_the_spacing_above_the_value() {
    assert_eq!(ulp(1.0).unwrap(), f64::EPSILON);
    assert_eq!(ulp(0.0).unwrap(), f64::from_bits(1));
    assert_eq!(ulp(f64::MAX).unwrap(), 2f64.powi(971));
    assert_eq!(ulp(f64::INFINITY).unwrap(), f64::INFINITY);
    assert!(ulp(f64::NAN).unwrap().is_nan());
}

#[test]
fn isclose_uses_relative_and_absolute_tolerances() {
    assert!(isclose(1.0, 1.0 + 1e-10, None, None).unwrap());
    assert!(!isclose(1.0, 1.1, None, None).unwrap());
    assert!(isclose(0.0, 1e-12, None, Some(1e-9)).unwrap());
    assert!(!isclose(f64::NAN, f64::NAN, None, None).unwrap());
    assert!(isclose(f64::INFINITY, f64::INFINITY, None, None).unwrap());
}

#[test]
fn isclose_rejects_negative_tolerances() {
    assert_eq!(
        isclose(1.0, 1.0, Some(-1.0), None).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        isclose(1.0, 1.0, None, Some(-1.0)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
}
