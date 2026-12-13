use ferropy_runtime::{PyInt, PyNumber};

#[test]
fn promotion_and_order() {
    let max = PyInt::from(i64::MAX);
    let large = max.clone() + 1.into();
    assert_eq!(large, -PyInt::from(i64::MIN));
    assert!(large > max);
    assert_eq!(large.clone() - 1.into(), max);
    assert_eq!(
        large.clone() * 2.into(),
        "0x1_0000_0000_0000_0000".parse().unwrap()
    );
    assert!(PyNumber::from(large + 1.into()) > PyNumber::from(9_223_372_036_854_775_808.0));
    assert_eq!(PyNumber::from(PyInt::from(0)), PyNumber::from(-0.0));
}

#[test]
fn exact_division() {
    for (n, d, expected) in [
        (9_007_199_254_740_993, 3, 3_002_399_751_580_331.0_f64),
        (0, -1, -0.0),
        (-1, 10, -0.1),
    ] {
        assert_eq!(
            PyInt::from(n).true_div(d.into()).unwrap().to_bits(),
            expected.to_bits()
        );
    }
    let huge: PyInt = format!("1{}", "0".repeat(400)).parse().unwrap();
    assert_eq!(
        huge.clone().true_div(huge.clone()).unwrap().to_bits(),
        1.0_f64.to_bits()
    );
    assert!(huge.true_div(1.into()).is_err());
    let tiny: PyInt = format!("0b1{}", "0".repeat(1075)).parse().unwrap();
    assert_eq!(PyInt::from(1).true_div(tiny.clone()).unwrap().to_bits(), 0);
    assert_eq!(PyInt::from(3).true_div(tiny).unwrap().to_bits(), 2);
}

#[test]
fn decimal_digit_limit() {
    let power = |digits: usize| {
        format!("1{}", "0".repeat(digits - 1))
            .parse::<PyInt>()
            .unwrap()
    };
    let limit = power(4300);
    assert_eq!(limit.to_str().unwrap().len(), 4300);
    assert!((-limit).to_str().is_ok());
    assert!(power(4301).to_str().is_err());
    // 2^14285 has 4301 digits and is rejected from its width alone.
    let mut wide = PyInt::from(1);
    for _ in 0..14285 {
        wide = wide * PyInt::from(2);
    }
    assert!(wide.to_str().is_err());
}
