use std::f64::consts::PI;

use num_bigint::BigInt;

use crate::{Complex64, PyFrozenSet, PyInt, PyList, PyTuple, Value, key::Refusal};

use super::hash;

// Expected values print from CPython 3.14.

fn int(n: impl Into<BigInt>) -> Value {
    Value::Int(PyInt::from(n.into()))
}

fn hashes(values: &[Value]) -> Vec<i64> {
    values
        .iter()
        .map(|value| hash(value).expect("hashable"))
        .collect()
}

#[test]
fn integers_hash_modulo_the_mersenne_prime() {
    let big = |exponent: u32| BigInt::from(2).pow(exponent);
    let values = vec![
        int(0),
        int(1),
        int(-1),
        int(-2),
        int(big(61) - 2),
        int(big(61) - 1),
        int(big(61)),
        int(-big(61)),
        int(big(63) - 1),
        int(-big(63)),
        int(big(64)),
        int(big(100)),
        int(-big(100) - 7),
        Value::Bool(true),
        Value::Bool(false),
    ];
    assert_eq!(
        hashes(&values),
        [
            0,
            1,
            -2,
            -2,
            2_305_843_009_213_693_950,
            0,
            1,
            -2,
            3,
            -4,
            8,
            549_755_813_888,
            -549_755_813_895,
            1,
            0,
        ]
    );
}

#[test]
fn floats_hash_as_equal_rationals() {
    let values = [
        0.0,
        -0.0,
        0.5,
        -1.5,
        1.0,
        0.1,
        1e300,
        -1e-300,
        5e-324,
        2f64.powi(61),
        1e16 + 2.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        PI,
    ];
    assert_eq!(
        hashes(&values.into_iter().map(Value::Float).collect::<Vec<_>>()),
        [
            0,
            0,
            1_152_921_504_606_846_976,
            -1_152_921_504_606_846_977,
            1,
            230_584_300_921_369_408,
            1_224_995_262_755_759_164,
            -482_449_582_752_280_463,
            16_777_216,
            1,
            10_000_000_000_000_002,
            314_159,
            -314_159,
            326_490_430_436_040_707,
        ]
    );
}

#[test]
fn complex_numbers_combine_their_parts() {
    let values = [
        Complex64::new(0.0, 1.0),
        Complex64::new(-0.0, -1.0),
        Complex64::new(1.5, 2.5),
        Complex64::new(-1.0, 0.0),
        Complex64::new(0.1, -0.2),
    ];
    assert_eq!(
        hashes(&values.into_iter().map(Value::Complex).collect::<Vec<_>>()),
        [
            1_000_003,
            -2_000_006,
            4_611_686_018_429_387_911,
            -2,
            -1_152_921_504_632_447_040,
        ]
    );
}

fn tuple(values: Vec<Value>) -> Value {
    Value::Tuple(PyTuple::new(values))
}

fn frozenset(values: Vec<Value>) -> Value {
    Value::FrozenSet(PyFrozenSet::new(values).expect("hashable"))
}

#[test]
fn equal_values_hash_alike() {
    let pairs = [
        (
            tuple(vec![int(1), Value::Float(2.0)]),
            tuple(vec![Value::Bool(true), int(2)]),
        ),
        (
            frozenset(vec![int(3), int(1), int(2)]),
            frozenset(vec![int(2), int(3), int(1)]),
        ),
        (
            frozenset(vec![frozenset(vec![int(1)])]),
            frozenset(vec![frozenset(vec![Value::Float(1.0)])]),
        ),
        (Value::Str("abc".into()), Value::Str("abc".into())),
        (Value::None, Value::None),
    ];
    for (a, b) in pairs {
        assert_eq!(hash(&a).unwrap(), hash(&b).unwrap(), "{a:?} and {b:?}");
    }
}

#[test]
fn containers_inside_tuples_are_unhashable() {
    let list = Value::List(PyList::new(vec![]));
    assert!(matches!(
        hash(&tuple(vec![int(1), tuple(vec![list])])),
        Err(Refusal::Unhashable("list"))
    ));
}
