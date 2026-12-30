use ferropy_runtime::{ExceptionKind, PyInt, PyList, PyNumber, Python, Value, range_contains};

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

#[test]
fn ranges_match_python() {
    let collect = |start: PyInt, stop: PyInt, step| {
        ferropy_runtime::range(start, stop, step)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let small = |start: i64, stop: i64, step| collect(start.into(), stop.into(), step);
    assert_eq!(small(0, 5, 1), "0 1 2 3 4");
    assert_eq!(small(1, 10, 3), "1 4 7");
    assert_eq!(small(10, 0, -3), "10 7 4 1");
    assert_eq!(small(5, 5, 1), "");
    assert_eq!(small(0, 5, -1), "");
    assert_eq!(small(i64::MAX, i64::MAX, -1), "");
    assert_eq!(small(i64::MAX - 1, i64::MAX, 1), (i64::MAX - 1).to_string());
    assert_eq!(
        small(i64::MIN + 1, i64::MIN, -1),
        (i64::MIN + 1).to_string()
    );
    // Bounds past i64 step through arbitrary-precision integers.
    let wide = PyInt::from(i64::MAX);
    let past = wide.clone() + PyInt::from(3);
    assert_eq!(
        collect(wide.clone(), past.clone(), 2),
        "9223372036854775807 9223372036854775809"
    );
    assert_eq!(
        collect(past, wide, -2),
        "9223372036854775810 9223372036854775808"
    );
}

#[test]
fn range_membership_takes_constant_time() {
    let huge = PyInt::from(i64::MAX) * PyInt::from(i64::MAX);
    let contains = |start: &PyInt, end: &PyInt, step, needle: Value| {
        range_contains(start.clone(), end.clone(), step, &needle).unwrap()
    };
    let zero = PyInt::from(0);
    let last = huge.clone() - 1.into();
    assert!(contains(&zero, &huge, 1, last.clone().into()));
    assert!(!contains(&zero, &huge, 1, huge.clone().into()));
    assert!(contains(&huge, &zero, -1, PyInt::from(1).into()));
    assert!(!contains(&huge, &zero, -1, zero.clone().into()));
    assert!(contains(&zero, &huge, 1, true.into()));
    assert!(!contains(&zero, &huge, 2, true.into()));
    assert!(contains(&zero, &huge, 1, 1e30.into()));
    assert!(contains(&zero, &huge, 1, (-0.0).into()));
    for absent in [0.5, -1.0, 1e300, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(!contains(&zero, &huge, 1, absent.into()), "{absent}");
    }
    assert!(!contains(&zero, &huge, 1, PyList::new(vec![]).into()));
    assert!(!contains(&zero, &huge, 1, Value::None));
    assert!(contains(
        &huge,
        &-huge.clone(),
        i64::MIN,
        huge.clone().into()
    ));
    assert!(!contains(&huge, &-huge.clone(), i64::MIN, last.into()));
}

#[test]
fn small_and_big_values() {
    let max = PyInt::from(i64::MAX);
    assert_eq!(max.small(), Some(i64::MAX));
    assert_eq!(max.big(), None);
    let large = max + 1.into();
    assert_eq!(large.small(), None);
    assert_eq!(
        large.big().map(ToString::to_string).as_deref(),
        Some("9223372036854775808")
    );
}

#[test]
fn shifts_cross_the_small_range() {
    let one = PyInt::from(1);
    let wide = one
        .clone()
        .shift_left(&PyInt::from(64), Python::V3_14)
        .unwrap();
    assert_eq!(wide, "0x1_0000_0000_0000_0000".parse().unwrap());
    assert_eq!(wide.clone().shift_right(&PyInt::from(64)).unwrap(), one);
    for (value, count, expected) in [(-1, 63, i64::MIN), (3, 61, 3 << 61), (-5, 0, -5)] {
        assert_eq!(
            PyInt::from(value)
                .shift_left(&PyInt::from(count), Python::V3_14)
                .unwrap(),
            expected.into()
        );
    }
    for (value, expected) in [(PyInt::from(7), 0), (-wide.clone(), -1), (wide.clone(), 0)] {
        assert_eq!(value.shift_right(&wide).unwrap(), expected.into());
    }
    assert_eq!(
        PyInt::from(0).shift_left(&wide, Python::V3_14).unwrap(),
        PyInt::from(0)
    );
    let error = |result: ferropy_runtime::Result<PyInt>| result.unwrap_err().kind();
    for (count, python, kind) in [
        (wide.clone(), Python::V3_13, ExceptionKind::MemoryError),
        (
            wide.clone() * 4.into(),
            Python::V3_13,
            ExceptionKind::OverflowError,
        ),
        (
            PyInt::from(1 << 62),
            Python::V3_14,
            ExceptionKind::MemoryError,
        ),
        (
            PyInt::from(i64::MAX),
            Python::V3_14,
            ExceptionKind::OverflowError,
        ),
    ] {
        assert_eq!(error(PyInt::from(1).shift_left(&count, python)), kind);
    }
    assert_eq!(
        error(PyInt::from(0).shift_left(&PyInt::from(-1), Python::V3_14)),
        ExceptionKind::ValueError
    );
}
