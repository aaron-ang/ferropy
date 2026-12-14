use ferropy_runtime::{Op, PyInt, PyNumber, Python};

#[test]
fn floor_identity() {
    for n in [i64::MIN, -7, -1, 0, 1, 7, i64::MAX] {
        for d in [i64::MIN, -3, -1, 1, 3, i64::MAX] {
            let (q, r) = PyInt::from(n).divmod(d.into(), Python::V3_14).unwrap();
            assert_eq!(PyInt::from(n).modulo(d.into(), Python::V3_14).unwrap(), r);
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
    let (_, r) = wide.clone().divmod((-7).into(), Python::V3_14).unwrap();
    assert_eq!(wide.clone().modulo((-7).into(), Python::V3_14).unwrap(), r);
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
fn zero_division_message_follows_the_target_release() {
    let int = || PyNumber::from(PyInt::from(1));
    let float = || PyNumber::from(1.0);
    let zero = || PyNumber::from(PyInt::from(0));
    let cases = [
        (int(), Op::Div, ["division by zero"; 3]),
        (
            int(),
            Op::FloorDiv,
            ["integer division or modulo by zero"; 3],
        ),
        (int(), Op::Mod, ["integer modulo by zero"; 3]),
        (float(), Op::Div, ["float division by zero"; 3]),
        (float(), Op::FloorDiv, ["float floor division by zero"; 3]),
        (
            float(),
            Op::Mod,
            ["float modulo", "float modulo", "float modulo by zero"],
        ),
    ];
    let releases = [Python::V3_11, Python::V3_12, Python::V3_13];
    for (a, op, before) in cases {
        for (python, message) in releases.into_iter().zip(before) {
            let error = a.clone().binary(op, zero(), python).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("ZeroDivisionError: {message}"),
                "{op:?} on {python:?}"
            );
        }
        for python in [Python::V3_14, Python::V3_15] {
            let error = a.clone().binary(op, zero(), python).unwrap_err();
            assert_eq!(error.to_string(), "ZeroDivisionError: division by zero");
        }
    }
    let wide = "1".repeat(31).parse::<PyInt>().unwrap();
    let error = wide.clone().modulo(0.into(), Python::V3_12).unwrap_err();
    assert_eq!(
        error.to_string(),
        "ZeroDivisionError: integer modulo by zero"
    );
    let error = wide.divmod(0.into(), Python::V3_12).unwrap_err();
    assert_eq!(
        error.to_string(),
        "ZeroDivisionError: integer division or modulo by zero"
    );
}
