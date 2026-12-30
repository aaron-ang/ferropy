use std::f64::consts::SQRT_2;

use crate::{ExceptionKind, Source, Value};

use super::{dist, hypot};

#[test]
fn hypot_of_no_coordinates_is_zero() {
    assert_eq!(hypot(&[]).unwrap(), 0.0);
}

#[test]
fn hypot_is_the_euclidean_length() {
    assert_eq!(hypot(&[3.0, 4.0]).unwrap(), 5.0);
    assert_eq!(hypot(&[-3.0]).unwrap(), 3.0);
}

#[test]
fn hypot_with_an_infinity_is_infinite_even_beside_nan() {
    assert_eq!(hypot(&[f64::NAN, f64::INFINITY]).unwrap(), f64::INFINITY);
    assert!(hypot(&[f64::NAN, 1.0]).unwrap().is_nan());
}

#[test]
fn hypot_does_not_overflow_for_large_coordinates() {
    assert_eq!(hypot(&[1e308, 1e308]).unwrap(), 1e308 * SQRT_2);
}

#[test]
fn dist_of_mismatched_dimensions_raises_value_error() {
    let error = dist(
        Source::values(vec![Value::Float(1.0)]),
        Source::values(vec![Value::Float(1.0), Value::Float(2.0)]),
    )
    .unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    assert_eq!(
        error.message(),
        "both points must have the same number of dimensions"
    );
}

#[test]
fn dist_between_integer_points_is_the_length_of_the_difference() {
    let p = Source::values(vec![Value::Int(1.into()), Value::Int(2.into())]);
    let q = Source::values(vec![Value::Int(4.into()), Value::Int(6.into())]);
    assert_eq!(dist(p, q).unwrap(), 5.0);
}
