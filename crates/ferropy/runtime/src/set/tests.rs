use std::fmt::Debug;

use num_bigint::BigInt;

use crate::{Complex64, PyDict, PyFrozenSet, PyInt, PyList, PySet, PyTuple, Python, Result, Value};

use super::Source;

const PYTHON: Python = Python::V3_14;

fn int(n: impl Into<BigInt>) -> Value {
    Value::Int(PyInt::from(n.into()))
}

fn ints(values: impl IntoIterator<Item = i64>) -> Vec<Value> {
    values.into_iter().map(int).collect()
}

fn set(values: impl IntoIterator<Item = i64>) -> PySet {
    PySet::from_values(ints(values), PYTHON).unwrap()
}

fn range(values: impl IntoIterator<Item = i64>) -> Source {
    Source::values(ints(values))
}

fn show(value: impl Into<Value>) -> String {
    value.into().repr(PYTHON).unwrap()
}

// The reprs of the elements, sorted, since sets iterate in no fixed order.
fn sorted(set: impl IntoIterator<Item = Result<Value>>) -> Vec<String> {
    let mut elements: Vec<String> = set.into_iter().map(|value| show(value.unwrap())).collect();
    elements.sort();
    elements
}

fn error(result: Result<impl Debug>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn equal_numbers_are_one_element() {
    let s = PySet::from_values(
        vec![
            int(1),
            Value::Float(1.0),
            Value::Bool(true),
            Value::Float(2.5),
        ],
        PYTHON,
    )
    .unwrap();
    assert_eq!(sorted(s.clone()), ["1", "2.5"]);
    assert!(s.contains(&Value::Bool(true), PYTHON).unwrap());
    assert!(
        s.contains(&Value::Complex(Complex64::new(2.5, 0.0)), PYTHON)
            .unwrap()
    );
}

#[test]
fn operators_combine_elements() {
    let a = set((0..40).step_by(3));
    let b = set((0..40).step_by(4));
    let both = |f: &dyn Fn(&PySet, &PySet) -> PySet| (sorted(f(&a, &b)), sorted(f(&b, &a)));
    let union = both(&|x, y| x.union(vec![y.clone().into()], PYTHON).unwrap());
    assert_eq!(union.0, union.1);
    assert_eq!(union.0.len(), 20);
    let common = both(&|x, y| x.intersection(vec![y.clone().into()]).unwrap());
    assert_eq!(
        common,
        (sorted(set([0, 12, 24, 36])), sorted(set([0, 12, 24, 36])))
    );
    let only = both(&|x, y| x.difference(vec![y.clone().into()], PYTHON).unwrap());
    assert_eq!(only.0, sorted(set([3, 6, 9, 15, 18, 21, 27, 30, 33, 39])));
    assert_eq!(only.1, sorted(set([4, 8, 16, 20, 28, 32])));
    let either = both(&|x, y| x.symmetric_difference(y.clone().into(), PYTHON).unwrap());
    assert_eq!(either.0, either.1);
    assert_eq!(either.0.len(), 16);
}

#[test]
fn methods_accept_any_iterable() {
    let a = set((0..40).step_by(3));
    assert_eq!(
        sorted(a.intersection(vec![range([36, 12, 0, 99, 24])]).unwrap()),
        sorted(set([0, 12, 24, 36]))
    );
    let big = set(0..200);
    assert_eq!(
        sorted(
            set([1, 500, 3])
                .difference(vec![big.clone().into()], PYTHON)
                .unwrap()
        ),
        ["500"]
    );
    let odd = big
        .difference(vec![range((0..200).step_by(2))], PYTHON)
        .unwrap();
    assert_eq!(sorted(odd), sorted(set((1..200).step_by(2))));
    let union = a
        .union(
            vec![range([100, 1]), range([7, 3]), set([64]).into()],
            PYTHON,
        )
        .unwrap();
    assert_eq!(union.len(), 18);
    assert_eq!(
        sorted(
            a.symmetric_difference(range([0, 1, 2, 3, 99]), PYTHON)
                .unwrap()
        ),
        sorted(set([
            1, 2, 99, 6, 9, 12, 15, 18, 21, 24, 27, 30, 33, 36, 39
        ]))
    );
}

#[test]
fn in_place_methods_update_the_receiver() {
    let u = set(0..5);
    let dict = PyDict::new(PYTHON);
    for (key, value) in [(10, 1), (9, 2), (-3, 3)] {
        dict.set(int(key), int(value)).unwrap();
    }
    u.update(vec![dict.into()], PYTHON).unwrap();
    assert_eq!(sorted(u), sorted(set([0, 1, 2, 3, 4, 9, 10, -3])));

    let d = set(0..10);
    d.difference_update(vec![range((0..10).step_by(3))], PYTHON)
        .unwrap();
    assert_eq!(sorted(d.clone()), sorted(set([1, 2, 4, 5, 7, 8])));
    d.intersection_update(vec![range([1, 2, 4, 5, 7])]).unwrap();
    assert_eq!(sorted(d.clone()), sorted(set([1, 2, 4, 5, 7])));
    d.symmetric_difference_update(set([1, 100]).into(), PYTHON)
        .unwrap();
    assert_eq!(sorted(d), sorted(set([2, 4, 5, 7, 100])));
}

#[test]
fn pop_removes_each_element_once() {
    let s = set(0..100);
    let mut popped: Vec<String> = (0..100).map(|_| show(s.pop().unwrap())).collect();
    popped.sort();
    assert_eq!(popped, sorted(set(0..100)));
    assert_eq!(error(s.pop()), "KeyError: 'pop from an empty set'");
}

#[test]
fn frozensets_format_hash_and_nest() {
    let tuple = Value::Tuple(PyTuple::new(ints([1, 2])));
    let mut values = ints([3, 1, 2]);
    values.push(tuple);
    let f = PyFrozenSet::new(values, PYTHON).unwrap();
    assert!(show(f.clone()).starts_with("frozenset({"));
    assert_eq!(sorted(f.clone()), ["(1, 2)", "1", "2", "3"]);
    let forward = PyFrozenSet::new(ints(0..50), PYTHON).unwrap();
    let backward = PyFrozenSet::new(ints((0..50).rev()), PYTHON).unwrap();
    assert_eq!(forward.hash(), backward.hash());
    let empty = PyFrozenSet::new(Vec::new(), PYTHON).unwrap();
    assert_eq!(show(empty.clone()), "frozenset()");
    assert_eq!(show(PySet::new()), "set()");
    assert!(
        PyFrozenSet::from_source(f.clone().into(), PYTHON)
            .unwrap()
            .ptr_eq(&f)
    );

    let one = PyFrozenSet::new(ints([1]), PYTHON).unwrap();
    let nested = PySet::from_values(vec![one.into(), empty.into()], PYTHON).unwrap();
    assert_eq!(sorted(nested.clone()), ["frozenset()", "frozenset({1})"]);
    assert!(nested.contains(&set([1]).into(), PYTHON).unwrap());
}

#[test]
fn comparisons_test_subsets() {
    let pair = PyFrozenSet::new(ints([2, 1]), PYTHON).unwrap();
    assert!(set([1, 2]).equals(&pair.into()));
    assert!(set([1]).less(&set([1, 2]).into()));
    assert!(set([1, 2]).greater(&set([1]).into()));
    assert!(!set([1]).less(&set([1]).into()));
    assert!(set([1, 2]).is_disjoint(range([3]), PYTHON).unwrap());
    assert!(set([1]).is_subset(range(0..3), PYTHON).unwrap());
    assert!(set([1, 5]).is_superset(range([5]), PYTHON).unwrap());
}

#[test]
fn errors_match_cpython() {
    let tuple = Value::Tuple(PyTuple::new(ints([1, 2])));
    assert_eq!(error(set([1]).remove(&tuple, PYTHON)), "KeyError: (1, 2)");
    let own = set([1]);
    assert_eq!(
        error(own.remove(&own.clone().into(), PYTHON)),
        "KeyError: {1}"
    );

    let list = Value::List(PyList::new(Vec::new()));
    assert_eq!(
        error(set([1]).add(list.clone(), Python::V3_13)),
        "TypeError: unhashable type: 'list'"
    );
    assert_eq!(
        error(set([1]).add(list.clone(), PYTHON)),
        "TypeError: cannot use 'list' as a set element (unhashable type: 'list')"
    );
    let holder = Value::Tuple(PyTuple::new(vec![list.clone()]));
    assert_eq!(
        error(set([1]).add(holder, PYTHON)),
        "TypeError: cannot use 'tuple' as a set element (unhashable type: 'list')"
    );
    assert_eq!(
        error(set([1]).intersection(vec![Source::values([list.clone()])])),
        "TypeError: unhashable type: 'list'"
    );
    assert_eq!(error(list.hash()), "TypeError: unhashable type: 'list'");
}

#[test]
fn iteration_stops_once_the_size_changes() {
    let s = set([1, 2]);
    let mut iter = s.clone().into_iter();
    iter.next().unwrap().unwrap();
    s.add(int(3), PYTHON).unwrap();
    assert_eq!(
        error(iter.next().unwrap()),
        "RuntimeError: Set changed size during iteration"
    );
    s.discard(&int(3), PYTHON).unwrap();
    assert_eq!(
        error(iter.next().unwrap()),
        "RuntimeError: Set changed size during iteration"
    );
}

#[test]
fn in_place_methods_iterate_their_own_receiver() {
    let s = set([1, 2]);
    s.update(vec![Source::fallible(s.clone())], PYTHON).unwrap();
    assert_eq!(sorted(s.clone()), ["1", "2"]);
    assert_eq!(
        error(s.difference_update(vec![Source::fallible(s.clone())], PYTHON)),
        "RuntimeError: Set changed size during iteration"
    );
    assert_eq!(s.len(), 1);
    s.symmetric_difference_update(Source::fallible(s.clone()), PYTHON)
        .unwrap();
    assert_eq!(show(s), "set()");
}

fn nested(depth: usize) -> Value {
    (0..depth).fold(Value::FrozenSet(PyFrozenSet::default()), |inner, _| {
        Value::FrozenSet(PyFrozenSet::new(vec![inner], PYTHON).unwrap())
    })
}

#[test]
fn deep_frozensets_compare_without_overflowing_the_stack() {
    let (a, b) = (nested(200_000), nested(200_000));
    assert!(super::equal(&a, &b));
    assert!(!super::equal(&a, &nested(199_999)));
}

// CPython's set_repr formats a list of the elements before 3.12, and the
// list counts against the recursion limit as well.
#[test]
fn nested_set_reprs_count_their_element_lists_before_3_12() {
    let value = nested(600);
    assert!(value.repr(Python::V3_11).is_err());
    assert!(value.repr(Python::V3_12).is_ok());
}
