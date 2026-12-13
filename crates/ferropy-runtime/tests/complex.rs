use ferropy_runtime::{Complex64, Op, PyNumber, Python};

#[test]
fn scaled_division() {
    let z = PyNumber::from(Complex64::new(1e300, 1e300));
    let ratio = z.clone().binary(Op::Div, z, Python::V3_12).unwrap();
    assert_eq!(ratio.to_string(), "(1+0j)");
}

#[test]
fn formatting() {
    for (re, im, expected) in [
        (0.0, -0.0, "-0j"),
        (-0.0, 0.0, "(-0+0j)"),
        (1.0, -1e-5, "(1-1e-05j)"),
        (f64::NAN, -f64::NAN, "(nan+nanj)"),
    ] {
        assert_eq!(PyNumber::from(Complex64::new(re, im)).to_string(), expected);
    }
}

// Expected values come from CPython 3.12 and 3.14.
#[test]
fn mixed_real_operands_follow_the_target_release() {
    let inf = f64::INFINITY;
    let z = |re, im| PyNumber::from(Complex64::new(re, im));
    let x = |n: f64| PyNumber::from(n);
    for (a, op, b, before, after) in [
        (z(inf, 0.0), Op::Mul, x(2.0), "(inf+nanj)", "(inf+0j)"),
        (x(-1.0), Op::Mul, z(0.0, 0.0), "(-0+0j)", "(-0-0j)"),
        (x(1.0), Op::Add, z(-0.0, -0.0), "(1+0j)", "(1-0j)"),
        (x(1.0), Op::Sub, z(0.0, 0.0), "(1+0j)", "(1-0j)"),
        (z(inf, inf), Op::Div, x(2.0), "(nan+nanj)", "(inf+infj)"),
        (x(1.0), Op::Div, z(inf, 0.0), "0j", "-0j"),
        (
            z(1.0, inf),
            Op::Mul,
            z(2.0, 0.0),
            "(nan+infj)",
            "(nan+infj)",
        ),
        (
            z(inf, inf),
            Op::Mul,
            z(1.0, 0.0),
            "(nan+nanj)",
            "(inf+infj)",
        ),
    ] {
        for (python, expected) in [(Python::V3_12, before), (Python::V3_14, after)] {
            let result = a.clone().binary(op, b.clone(), python).unwrap();
            assert_eq!(result.to_string(), expected, "{a} {op:?} {b} on {python:?}");
        }
    }
}

#[test]
fn zero_division_message_follows_the_target_release() {
    let z = PyNumber::from(Complex64::new(1.0, 1.0));
    for (python, message) in [
        (Python::V3_12, "ZeroDivisionError: complex division by zero"),
        (Python::V3_14, "ZeroDivisionError: division by zero"),
    ] {
        let error = z
            .clone()
            .binary(Op::Div, PyNumber::from(0.0), python)
            .unwrap_err();
        assert_eq!(error.to_string(), message);
    }
}
