//! Each fast arm must give `CPython`'s result: compare every operation on
//! native operands, and on objects from Python, with what the `operator`
//! module's C API call returns or raises.

#![cfg(not(no_python))]

mod support;

use std::ffi::CString;

use pyo3::{
    Bound, PyAny, PyResult, Python,
    types::{PyAnyMethods as _, PyBool, PyModule},
};

use ferropy_cpython::{Float, Int};
use ferropy_runtime::PyInt;

// The value's type and repr, or the exception's type and message.
fn outcome(result: PyResult<Bound<'_, PyAny>>) -> String {
    match result {
        Ok(value) => format!("{} {}", value.get_type(), value.repr().unwrap()),
        Err(err) => format!("raised {err}"),
    }
}

fn expected<'py>(
    operator: &Bound<'py, PyModule>,
    name: &str,
    args: &[&Bound<'py, PyAny>],
) -> String {
    let function = operator.getattr(name).unwrap();
    let result = match args {
        [x] => function.call1((x,)),
        [x, y] => function.call1((x, y)),
        _ => unreachable!(),
    };
    // A comparison in a condition is its result's truth.
    let result = result.and_then(|value| match name {
        "lt" | "le" | "gt" | "ge" | "eq" | "ne" => {
            Ok(value.is_truthy()?.into_pyobject_any(value.py()))
        }
        _ => Ok(value),
    });
    outcome(result)
}

trait IntoAny {
    fn into_pyobject_any(self, py: Python<'_>) -> Bound<'_, PyAny>;
}

impl IntoAny for bool {
    fn into_pyobject_any(self, py: Python<'_>) -> Bound<'_, PyAny> {
        PyBool::new(py, self).to_owned().into_any()
    }
}

#[allow(clippy::type_complexity)]
fn int_binary<'py>() -> Vec<(
    &'static str,
    fn(&Int<'py>, Python<'py>, &Int<'py>) -> PyResult<Int<'py>>,
)> {
    vec![
        ("add", Int::add),
        ("iadd", Int::iadd),
        ("sub", Int::sub),
        ("isub", Int::isub),
        ("mul", Int::mul),
        ("imul", Int::imul),
        ("floordiv", Int::floor_div),
        ("ifloordiv", Int::ifloor_div),
        ("mod", Int::rem),
        ("imod", Int::irem),
        ("pow", Int::pow),
        ("ipow", Int::ipow),
        ("lshift", Int::lshift),
        ("ilshift", Int::ilshift),
        ("rshift", Int::rshift),
        ("irshift", Int::irshift),
        ("and_", Int::bitand),
        ("iand", Int::ibitand),
        ("or_", Int::bitor),
        ("ior", Int::ibitor),
        ("xor", Int::bitxor),
        ("ixor", Int::ibitxor),
    ]
}

#[allow(clippy::type_complexity)]
fn int_compare<'py>() -> Vec<(
    &'static str,
    fn(&Int<'py>, Python<'py>, &Int<'py>) -> PyResult<bool>,
)> {
    vec![
        ("lt", Int::lt),
        ("le", Int::le),
        ("gt", Int::gt),
        ("ge", Int::ge),
        ("eq", Int::eq),
        ("ne", Int::ne),
    ]
}

#[cfg(target_pointer_width = "64")]
#[test]
fn integer_storage_is_two_words() {
    assert_eq!(size_of::<Int<'_>>(), 16);
    assert_eq!(size_of::<PyInt>(), 16);
}

const INTS: &[i64] = &[
    0,
    1,
    -1,
    2,
    3,
    -3,
    7,
    -7,
    62,
    63,
    64,
    (1 << 30) - 1,
    1 << 30,
    -(1 << 30),
    1 << 31,
    (1 << 53) + 1,
    1 << 53,
    -(1 << 53),
    1 << 62,
    i64::MAX,
    i64::MIN,
    i64::MIN + 1,
];

#[test]
fn runtime_division_matches_cpython() {
    support::python(|py| {
        for &x in INTS {
            let numerator = Int::from(x).into_object(py);
            for &y in INTS {
                let actual = PyInt::from(x).true_div(y.into());
                let expected = numerator.div(y);
                if y == 0 {
                    assert_eq!(
                        actual.unwrap_err().to_string(),
                        expected.unwrap_err().to_string()
                    );
                } else {
                    let expected: f64 = expected.unwrap().extract().unwrap();
                    assert_eq!(actual.unwrap().to_bits(), expected.to_bits(), "{x} / {y}");
                }
            }
        }
    });
}

// Operations whose generic results would take too long to compute.
fn too_big(name: &str, y: i64) -> bool {
    match name {
        "pow" | "ipow" => !(-64..=64).contains(&y),
        "lshift" | "ilshift" => y > 128,
        _ => false,
    }
}

fn int_cases(py: Python<'_>) -> Vec<(String, Int<'_>, Int<'_>)> {
    let mut cases = Vec::new();
    for &x in INTS {
        for &y in INTS {
            let object = |v: i64| Int::from(v).into_object(py);
            cases.push((format!("{x}, {y}"), Int::from(x), Int::from(y)));
            cases.push((
                format!("object {x}, {y}"),
                Int::from(object(x)),
                Int::from(y),
            ));
            cases.push((
                format!("{x}, object {y}"),
                Int::from(x),
                Int::from(object(y)),
            ));
            cases.push((
                format!("object {x}, object {y}"),
                Int::from(object(x)),
                Int::from(object(y)),
            ));
        }
    }
    cases
}

#[test]
fn int_operations_match_cpython() {
    support::python(|py| {
        let operator = py.import("operator").unwrap();
        for (label, x, y) in int_cases(py) {
            let (bx, by) = (x.to_object(py), y.to_object(py));
            let y_value: i64 = by.extract().unwrap();
            for (name, op) in int_binary() {
                if too_big(name, y_value) {
                    continue;
                }
                let actual = outcome(op(&x, py, &y).map(|value| value.into_object(py)));
                assert_eq!(
                    actual,
                    expected(&operator, name, &[&bx, &by]),
                    "{name}({label})"
                );
            }
            for (name, op) in int_compare() {
                let actual = outcome(op(&x, py, &y).map(|value| value.into_pyobject_any(py)));
                assert_eq!(
                    actual,
                    expected(&operator, name, &[&bx, &by]),
                    "{name}({label})"
                );
            }
            let actual = outcome(x.true_div(py, &y).map(|value| value.into_object(py)));
            assert_eq!(
                actual,
                expected(&operator, "truediv", &[&bx, &by]),
                "truediv({label})"
            );
            let actual = outcome(x.neg(py).map(|value| value.into_object(py)));
            assert_eq!(actual, expected(&operator, "neg", &[&bx]), "neg({label})");
            let actual = outcome(x.invert(py).map(|value| value.into_object(py)));
            assert_eq!(
                actual,
                expected(&operator, "invert", &[&bx]),
                "invert({label})"
            );
        }
    });
}

// Values that take the generic arm: big ints, bools, subclasses that
// override the operators, and an `IntEnum`.
const GENERIC_INTS: &str = r"
import enum
class Sub(int):
    def __add__(self, other): return 'Sub.__add__'
    def __iadd__(self, other): return 'Sub.__iadd__'
    def __lt__(self, other): return []
class Color(enum.IntEnum):
    RED = 5
values = [True, False, 2**64, -2**64, 2**63, Sub(3), Color.RED, 5]
";

#[test]
fn generic_int_operations_match_cpython() {
    support::python(|py| {
        let operator = py.import("operator").unwrap();
        let module = PyModule::from_code(
            py,
            &CString::new(GENERIC_INTS).unwrap(),
            c"generic.py",
            c"generic",
        )
        .unwrap();
        let values: Vec<Bound<'_, PyAny>> = module.getattr("values").unwrap().extract().unwrap();
        for x in &values {
            for y in &values {
                let label = format!("{x:?}, {y:?}");
                let (ix, iy) = (Int::from(x.clone()), Int::from(y.clone()));
                for (name, op) in int_binary() {
                    if too_big(name, iy.to_object(py).extract::<i64>().unwrap_or(i64::MAX)) {
                        continue;
                    }
                    let actual = outcome(op(&ix, py, &iy).map(|value| value.into_object(py)));
                    assert_eq!(
                        actual,
                        expected(&operator, name, &[x, y]),
                        "{name}({label})"
                    );
                }
                for (name, op) in int_compare() {
                    let actual = outcome(op(&ix, py, &iy).map(|value| value.into_pyobject_any(py)));
                    assert_eq!(
                        actual,
                        expected(&operator, name, &[x, y]),
                        "{name}({label})"
                    );
                }
            }
        }
    });
}

// A value read from Python stays the same object.
#[test]
fn unchanged_ints_keep_their_identity() {
    support::python(|py| {
        for value in [1000, 1 << 40] {
            let object = Int::from(value).into_object(py);
            let int = Int::from(object.clone());
            assert!(int.to_object(py).is(&object));
            assert!(int.into_object(py).is(&object));
        }
    });
}

#[allow(clippy::type_complexity)]
fn float_binary<'py>() -> Vec<(
    &'static str,
    fn(&Float<'py>, Python<'py>, &Float<'py>) -> PyResult<Float<'py>>,
)> {
    vec![
        ("add", Float::add),
        ("iadd", Float::iadd),
        ("sub", Float::sub),
        ("isub", Float::isub),
        ("mul", Float::mul),
        ("imul", Float::imul),
        ("truediv", Float::true_div),
        ("itruediv", Float::itrue_div),
        ("floordiv", Float::floor_div),
        ("ifloordiv", Float::ifloor_div),
        ("mod", Float::rem),
        ("imod", Float::irem),
    ]
}

// The mixed operations with an `int` on the left and on the right.
#[allow(clippy::type_complexity)]
fn mixed_binary<'py>() -> Vec<(
    &'static str,
    fn(Python<'py>, &Int<'py>, &Float<'py>) -> PyResult<Float<'py>>,
    fn(Python<'py>, &Float<'py>, &Int<'py>) -> PyResult<Float<'py>>,
)> {
    vec![
        ("add", Float::add_mixed, Float::add_mixed),
        ("iadd", Float::iadd_mixed, Float::iadd_mixed),
        ("sub", Float::sub_mixed, Float::sub_mixed),
        ("isub", Float::isub_mixed, Float::isub_mixed),
        ("mul", Float::mul_mixed, Float::mul_mixed),
        ("imul", Float::imul_mixed, Float::imul_mixed),
        ("truediv", Float::true_div_mixed, Float::true_div_mixed),
        ("itruediv", Float::itrue_div_mixed, Float::itrue_div_mixed),
        ("floordiv", Float::floor_div_mixed, Float::floor_div_mixed),
        (
            "ifloordiv",
            Float::ifloor_div_mixed,
            Float::ifloor_div_mixed,
        ),
        ("mod", Float::rem_mixed, Float::rem_mixed),
        ("imod", Float::irem_mixed, Float::irem_mixed),
    ]
}

#[allow(clippy::type_complexity)]
fn float_compare<'py>() -> Vec<(
    &'static str,
    fn(&Float<'py>, Python<'py>, &Float<'py>) -> PyResult<bool>,
)> {
    vec![
        ("lt", Float::lt),
        ("le", Float::le),
        ("gt", Float::gt),
        ("ge", Float::ge),
        ("eq", Float::eq),
        ("ne", Float::ne),
    ]
}

const FLOATS: &[f64] = &[
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.1,
    1.5,
    -2.5,
    3.0,
    7.0,
    -7.0,
    1e308,
    -1e308,
    5e-324,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
];

#[test]
fn float_operations_match_cpython() {
    support::python(|py| {
        let operator = py.import("operator").unwrap();
        // ty's `float` admits ints, which take the generic arm.
        let mut values: Vec<Float<'_>> = FLOATS.iter().map(|&f| Float::F(f)).collect();
        values.extend(
            FLOATS
                .iter()
                .map(|&f| Float::Obj(Float::F(f).into_object(py))),
        );
        values.extend([0, 3, -7, 1 << 60].map(|i: i64| Float::Obj(Int::from(i).into_object(py))));
        for x in &values {
            for y in &values {
                let (bx, by) = (x.to_object(py), y.to_object(py));
                let label = format!("{bx}, {by}");
                for (name, op) in float_binary() {
                    let actual = outcome(op(x, py, y).map(|value| value.into_object(py)));
                    assert_eq!(
                        actual,
                        expected(&operator, name, &[&bx, &by]),
                        "{name}({label})"
                    );
                }
                for (name, op) in float_compare() {
                    let actual = outcome(op(x, py, y).map(|value| value.into_pyobject_any(py)));
                    assert_eq!(
                        actual,
                        expected(&operator, name, &[&bx, &by]),
                        "{name}({label})"
                    );
                }
            }
            let actual = outcome(x.neg(py).map(|value| value.into_object(py)));
            assert_eq!(
                actual,
                expected(&operator, "neg", &[&x.to_object(py)]),
                "neg"
            );
        }
    });
}

// An `int` operand becomes a double only beside a `float`: ty's `float`
// admits ints, and arithmetic on two ints makes an int.
#[test]
fn mixed_operations_match_cpython() {
    support::python(|py| {
        let operator = py.import("operator").unwrap();
        let mut floats: Vec<Float<'_>> = [0.0, -2.5, 3.0, f64::NAN].map(Float::F).to_vec();
        floats.extend([0, 3, -7, 1 << 60].map(|i: i64| Float::Obj(Int::from(i).into_object(py))));
        let big = Int::from(1 << 62).into_object(py).mul(4).unwrap();
        let ints = [
            Int::from(0),
            Int::from(3),
            Int::from(-7),
            Int::from((1 << 53) + 1),
            Int::from(big),
        ];
        for x in &ints {
            for y in &floats {
                let (bx, by) = (x.to_object(py), y.to_object(py));
                for (name, left, right) in mixed_binary() {
                    let actual = outcome(left(py, x, y).map(|value| value.into_object(py)));
                    assert_eq!(
                        actual,
                        expected(&operator, name, &[&bx, &by]),
                        "{name}({bx}, {by})"
                    );
                    let actual = outcome(right(py, y, x).map(|value| value.into_object(py)));
                    assert_eq!(
                        actual,
                        expected(&operator, name, &[&by, &bx]),
                        "{name}({by}, {bx})"
                    );
                }
            }
        }
    });
}
