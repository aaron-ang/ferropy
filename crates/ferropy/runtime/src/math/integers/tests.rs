use std::ffi::c_long;

use num_bigint::BigInt;

use crate::{ExceptionKind, PyInt};

use super::{comb, factorial, factorial_count, gcd, isqrt, lcm, perm};

fn int(n: i64) -> PyInt {
    PyInt::from(n)
}

fn big(text: &str) -> PyInt {
    text.parse::<BigInt>().unwrap().into()
}

#[test]
fn comb_counts_choices_and_is_zero_beyond_n() {
    assert_eq!(comb(&int(5), &int(2)).unwrap(), int(10));
    assert_eq!(comb(&int(0), &int(0)).unwrap(), int(1));
    assert_eq!(comb(&int(3), &int(5)).unwrap(), int(0));
    assert_eq!(comb(&int(60), &int(30)).unwrap(), big("118264581564861424"));
}

#[test]
fn comb_of_a_big_n_is_exact() {
    let n = big("100000000000000000000");
    assert_eq!(comb(&n, &int(1)).unwrap(), n);
    assert_eq!(comb(&n, &int(0)).unwrap(), int(1));
}

#[test]
fn comb_rejects_negative_arguments_with_value_error() {
    assert_eq!(
        comb(&int(-1), &int(2)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        comb(&int(5), &int(-1)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
}

#[test]
fn comb_refuses_a_count_too_large_to_hold_in_a_machine_word() {
    let error = comb(&big("100000000000000000000"), &big("50000000000000000000")).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::OverflowError);
}

#[test]
fn perm_without_k_is_the_factorial() {
    assert_eq!(perm(&int(5), None).unwrap(), int(120));
}

#[test]
fn perm_counts_ordered_selections() {
    assert_eq!(perm(&int(5), Some(&int(2))).unwrap(), int(20));
    assert_eq!(perm(&int(5), Some(&int(0))).unwrap(), int(1));
    assert_eq!(perm(&int(2), Some(&int(5))).unwrap(), int(0));
}

#[test]
fn perm_of_a_big_n_is_exact() {
    assert_eq!(
        perm(&int(21), Some(&int(19))).unwrap(),
        big("25545471085854720000")
    );
    assert_eq!(
        perm(&big("100000000000000000000"), Some(&int(2))).unwrap(),
        big("9999999999999999999900000000000000000000")
    );
}

#[test]
fn perm_rejects_negative_arguments_with_value_error() {
    assert_eq!(
        perm(&int(-1), Some(&int(0))).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        perm(&int(3), Some(&int(-1))).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
}

#[test]
fn factorial_is_exact_for_small_and_large_arguments() {
    assert_eq!(factorial(&int(0)).unwrap(), int(1));
    assert_eq!(factorial(&int(20)).unwrap(), int(2_432_902_008_176_640_000));
    assert_eq!(
        factorial(&int(25)).unwrap(),
        big("15511210043330985984000000")
    );
}

#[test]
fn factorial_rejects_negative_and_huge_arguments() {
    assert_eq!(
        factorial(&int(-1)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        factorial(&big("9223372036854775808")).unwrap_err().kind(),
        ExceptionKind::OverflowError
    );
}

#[test]
fn factorial_takes_a_count_up_to_the_largest_c_long() {
    let limit = BigInt::from(c_long::MAX);
    let count = factorial_count(&limit.clone().into()).unwrap();
    assert_eq!(BigInt::from(count), limit);

    let above = PyInt::from(limit + 1);
    let message = format!("factorial() argument should not exceed {}", c_long::MAX);
    for error in [
        factorial(&above).unwrap_err(),
        perm(&above, None).unwrap_err(),
    ] {
        assert_eq!(error.kind(), ExceptionKind::OverflowError);
        assert_eq!(error.message(), message);
    }
}

#[test]
fn gcd_of_no_values_is_zero_and_never_negative() {
    assert_eq!(gcd(&[]).unwrap(), int(0));
    assert_eq!(gcd(&[int(-12), int(18)]).unwrap(), int(6));
    assert_eq!(gcd(&[int(0), int(-5)]).unwrap(), int(5));
    assert_eq!(gcd(&[int(12), int(18), int(24)]).unwrap(), int(6));
}

#[test]
fn gcd_of_big_values_is_exact() {
    let a = big("100000000000000000000000");
    let b = big("300000000000000000000");
    assert_eq!(gcd(&[a, b]).unwrap(), big("100000000000000000000"));
}

#[test]
fn lcm_of_no_values_is_one_and_zero_absorbs() {
    assert_eq!(lcm(&[]).unwrap(), int(1));
    assert_eq!(lcm(&[int(4), int(6)]).unwrap(), int(12));
    assert_eq!(lcm(&[int(-4), int(6)]).unwrap(), int(12));
    assert_eq!(lcm(&[int(0), int(5)]).unwrap(), int(0));
}

#[test]
fn lcm_of_big_values_is_exact() {
    let a = big("100000000000000000000000");
    let b = big("300000000000000000000");
    assert_eq!(lcm(&[a, b]).unwrap(), big("300000000000000000000000"));
}

#[test]
fn isqrt_is_the_floor_of_the_root() {
    assert_eq!(isqrt(&int(0)).unwrap(), int(0));
    assert_eq!(isqrt(&int(10)).unwrap(), int(3));
    assert_eq!(isqrt(&int(i64::MAX)).unwrap(), int(3_037_000_499));
    assert_eq!(
        isqrt(&big("100000000000000000000000000000000")).unwrap(),
        big("10000000000000000")
    );
}

#[test]
fn isqrt_rejects_a_negative_argument() {
    assert_eq!(
        isqrt(&int(-1)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
}
