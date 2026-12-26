use ferropy_runtime::{ExceptionKind, Op, PyInt, PyNumber, Python};

#[test]
fn floor_identity() {
    for n in [i64::MIN, -7, -1, 0, 1, 7, i64::MAX] {
        for d in [i64::MIN, -3, -1, 1, 3, i64::MAX] {
            let (q, r) = PyInt::from(n).divmod(d.into()).unwrap();
            assert_eq!(PyInt::from(n).modulo(d.into()).unwrap(), r);
            assert_eq!(q * d.into() + r.clone(), n.into());
            if d > 0 {
                assert!(r >= 0.into() && r < d.into());
            } else {
                assert!(r <= 0.into() && r > d.into());
            }
        }
    }
}

#[test]
fn modulo_takes_the_divisor_sign() {
    let wide = "1".repeat(31).parse::<PyInt>().unwrap();
    let (_, r) = wide.clone().divmod((-7).into()).unwrap();
    assert_eq!(wide.clone().modulo((-7).into()).unwrap(), r);
    assert!(r < 0.into());
}

#[test]
fn signed_zero_and_rounding() {
    let modulo = PyNumber::from(2.0)
        .binary(Op::Mod, (-1.0).into(), Python::V3_12)
        .unwrap();
    assert_eq!(modulo.to_string(), "-0.0");
    for (value, digits, expected) in [
        (2.675, 2, "2.67"),
        (-0.5, 0, "-0.0"),
        (1.25, 1, "1.2"),
        (1.75, 1, "1.8"),
        (2.5e25, -24, "2.5e+25"),
    ] {
        let result = PyNumber::from(value).round(Some(digits.into())).unwrap();
        assert_eq!(result.to_string(), expected);
    }
}

#[test]
fn zero_division_raises_on_every_release() {
    let int = || PyNumber::from(PyInt::from(1));
    let float = || PyNumber::from(1.0);
    let zero = || PyNumber::from(PyInt::from(0));
    let releases = [
        Python::V3_11,
        Python::V3_12,
        Python::V3_13,
        Python::V3_14,
        Python::V3_15,
    ];
    for a in [int(), float()] {
        for op in [Op::Div, Op::FloorDiv, Op::Mod] {
            for python in releases {
                let error = a.clone().binary(op, zero(), python).unwrap_err();
                assert_eq!(
                    error.kind(),
                    ExceptionKind::ZeroDivisionError,
                    "{op:?} on {python:?}"
                );
            }
        }
    }
    let wide = "1".repeat(31).parse::<PyInt>().unwrap();
    assert!(wide.clone().modulo(0.into()).is_err());
    assert!(wide.divmod(0.into()).is_err());
}

// The special cases of `float.__pow__`, by base and exponent.
#[test]
fn float_powers_of_special_values() {
    let exponents = [
        0.0,
        2.0,
        3.0,
        -2.0,
        -3.0,
        0.5,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    for (base, expected) in [
        (0.0, "1.0 0.0 0.0 error error 0.0 0.0 inf nan"),
        (-0.0, "1.0 0.0 -0.0 error error 0.0 0.0 inf nan"),
        (1.0, "1.0 1.0 1.0 1.0 1.0 1.0 1.0 1.0 1.0"),
        (-1.0, "1.0 1.0 -1.0 1.0 -1.0 complex 1.0 1.0 nan"),
        (2.0, "1.0 4.0 8.0 0.25 0.125 1.4142135623730951 inf 0.0 nan"),
        (-2.0, "1.0 4.0 -8.0 0.25 -0.125 complex inf 0.0 nan"),
        (0.5, "1.0 0.25 0.125 4.0 8.0 0.7071067811865476 0.0 inf nan"),
        (f64::INFINITY, "1.0 inf inf 0.0 0.0 inf inf 0.0 nan"),
        (f64::NEG_INFINITY, "1.0 inf -inf 0.0 -0.0 inf inf 0.0 nan"),
        (f64::NAN, "1.0 nan nan nan nan nan nan nan nan"),
    ] {
        let powers = exponents.map(|exponent| {
            match PyNumber::from(base).binary(Op::Pow, exponent.into(), Python::V3_14) {
                Ok(power) if power.to_string().ends_with("j)") => "complex".to_owned(),
                Ok(power) => power.to_string(),
                Err(_) => "error".to_owned(),
            }
        });
        assert_eq!(powers.join(" "), expected, "{base}");
    }
}
