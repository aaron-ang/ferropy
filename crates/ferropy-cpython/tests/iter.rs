#![cfg(not(no_python))]

mod support;

use std::ffi::CString;

use pyo3::{
    Bound, PyAny, Python,
    types::{PyAnyMethods as _, PyTuple},
};

use ferropy_cpython::{Int, iter::Range};

fn eval<'py>(py: Python<'py>, source: &str) -> Bound<'py, PyAny> {
    let source = CString::new(source).unwrap();
    py.eval(&source, None, None).unwrap()
}

// Up to the first 65 items of `range(*bounds)` as the native count gives
// them, or `None` if it leaves the range to Python.
fn count(py: Python<'_>, bounds: &[Int<'_>]) -> Option<Vec<String>> {
    let range = eval(py, "range");
    let bounds: Vec<_> = bounds.iter().collect();
    Range::count(&range, &bounds).map(|items| {
        items
            .take(65)
            .map(|item| item.unwrap().into_object(py).to_string())
            .collect()
    })
}

#[test]
fn counts_like_range() {
    support::python(|py| {
        let edges = [
            0,
            1,
            -1,
            2,
            -2,
            3,
            7,
            -7,
            10,
            i64::MAX,
            i64::MIN,
            i64::MAX - 1,
        ];
        let mut cases = Vec::new();
        for &stop in &edges {
            cases.push(vec![stop]);
            for &start in &edges {
                cases.push(vec![start, stop]);
                for &step in &edges {
                    if step != 0 {
                        cases.push(vec![start, stop, step]);
                    }
                }
            }
        }
        let range = eval(py, "range");
        for case in cases {
            let bounds: Vec<_> = case.iter().map(|&bound| Int::from(bound)).collect();
            let python: Vec<String> = range
                .call1(PyTuple::new(py, &case).unwrap())
                .unwrap()
                .try_iter()
                .unwrap()
                .take(65)
                .map(|item| item.unwrap().to_string())
                .collect();
            assert_eq!(count(py, &bounds).unwrap(), python, "range{case:?}");
        }
    });
}

#[test]
fn leaves_other_ranges_to_python() {
    support::python(|py| {
        let object = |source| Int::from(eval(py, source));
        // A zero step raises, a big int or an `int` subclass is not
        // counted natively, and another callee is called.
        assert_eq!(count(py, &[Int::from(0), Int::from(3), Int::from(0)]), None);
        assert_eq!(count(py, &[object("2**70")]), None);
        assert_eq!(count(py, &[object("True")]), None);
        assert_eq!(count(py, &[]), None);
        let four = [0, 1, 2, 3].map(Int::from);
        assert_eq!(count(py, &four), None);
        let len = eval(py, "len");
        assert!(Range::count(&len, &[&Int::from(3)]).is_none());
        assert_eq!(count(py, &[object("3")]).unwrap(), ["0", "1", "2"]);
    });
}

#[test]
fn iterates_range_objects() {
    support::python(|py| {
        let iterator = eval(py, "iter(range(2**70, 2**70 + 2))")
            .cast_into()
            .unwrap();
        let items: Vec<String> = Range::iterate(iterator)
            .map(|item| item.unwrap().into_object(py).to_string())
            .collect();
        assert_eq!(items, ["1180591620717411303424", "1180591620717411303425"]);
    });
}
