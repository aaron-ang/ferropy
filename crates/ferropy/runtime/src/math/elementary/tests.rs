use std::f64::consts::{FRAC_PI_4, LN_2};

use crate::{ExceptionKind, PyInt, Python};

use super::{
    acos, atan2, cbrt, copysign, exp, fma, fmod, gamma, lgamma, log, log2, pow, remainder, sqrt,
};

fn int(n: i64) -> PyInt {
    PyInt::from(n)
}

#[test]
fn domain_errors_raise_value_error() {
    assert_eq!(acos(2.0).unwrap_err().kind(), ExceptionKind::ValueError);
    assert_eq!(sqrt(-1.0).unwrap_err().kind(), ExceptionKind::ValueError);
    assert_eq!(
        fmod(f64::INFINITY, 1.0).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(gamma(-1.0).unwrap_err().kind(), ExceptionKind::ValueError);
    assert_eq!(gamma(0.0).unwrap_err().kind(), ExceptionKind::ValueError);
}

#[test]
fn overflow_from_finite_arguments_raises_overflow_error() {
    assert_eq!(
        exp(1000.0).unwrap_err().kind(),
        ExceptionKind::OverflowError
    );
    assert_eq!(
        pow(10.0, 400.0).unwrap_err().kind(),
        ExceptionKind::OverflowError
    );
}

#[test]
fn special_values_follow_the_documented_rules() {
    assert_eq!(exp(f64::NEG_INFINITY).unwrap(), 0.0);
    assert_eq!(cbrt(f64::NEG_INFINITY).unwrap(), f64::NEG_INFINITY);
    assert!(sqrt(f64::NAN).unwrap().is_nan());
    let zero = sqrt(-0.0).unwrap();
    assert!(zero == 0.0 && zero.is_sign_negative());
    assert_eq!(lgamma(0.0).unwrap_err().kind(), ExceptionKind::ValueError);
    assert_eq!(lgamma(f64::INFINITY).unwrap(), f64::INFINITY);
}

#[test]
fn pow_follows_c99_special_cases() {
    assert_eq!(
        pow(0.0, -1.0).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        pow(-8.0, 1.0 / 3.0).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(pow(-2.0, 3.0).unwrap(), -8.0);
    assert_eq!(pow(1.0, f64::NAN).unwrap(), 1.0);
    assert_eq!(pow(f64::NAN, 0.0).unwrap(), 1.0);
}

#[test]
fn log_of_an_integer_too_large_for_a_float_is_exact() {
    let mut big = PyInt::from(1);
    for _ in 0..2000 {
        big = big * PyInt::from(2);
    }
    let value = log(&big, None, Python::V3_14).unwrap();
    assert!((value - 2000.0 * LN_2).abs() < 1e-9);
    let value = log2(&big, Python::V3_14).unwrap();
    assert_eq!(value, 2000.0);
}

#[test]
fn log_of_zero_and_negatives_raises_value_error() {
    assert_eq!(
        log(&0.0_f64, None, Python::V3_14).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        log(&int(-1), None, Python::V3_14).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
}

#[test]
fn log_with_a_base_divides_the_logarithms() {
    let value = log(&int(8), Some(&int(2)), Python::V3_14).unwrap();
    assert!((value - 3.0).abs() < 1e-15);
}

#[test]
fn fma_rounds_once() {
    assert_eq!(fma(0.1, 10.0, -1.0).unwrap(), 5.551_115_123_125_783e-17);
    assert_eq!(fma(2.0, 3.0, 1.0).unwrap(), 7.0);
}

#[test]
fn fmod_and_remainder_differ_in_rounding_direction() {
    assert_eq!(fmod(-5.0, 3.0).unwrap(), -2.0);
    assert_eq!(remainder(5.0, 3.0).unwrap(), -1.0);
    assert_eq!(remainder(7.0, 2.0).unwrap(), -1.0);
    assert_eq!(fmod(5.0, f64::INFINITY).unwrap(), 5.0);
}

#[test]
fn atan2_gives_the_signed_angle_of_the_quadrant() {
    assert_eq!(atan2(1.0, -1.0).unwrap(), 3.0 * FRAC_PI_4);
    let zero = atan2(-0.0, 1.0).unwrap();
    assert!(zero == 0.0 && zero.is_sign_negative());
}

#[test]
fn copysign_takes_the_sign_bit_only() {
    assert_eq!(copysign(3.0, -0.0).unwrap(), -3.0);
    assert!(copysign(f64::NAN, -1.0).unwrap().is_sign_negative());
}

#[test]
fn gamma_of_integers_is_a_factorial() {
    assert_eq!(gamma(5.0).unwrap(), 24.0);
    assert_eq!(gamma(-0.0).unwrap_err().kind(), ExceptionKind::ValueError);
}
