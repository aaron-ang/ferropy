use num_bigint::BigInt;

use crate::{
    Complex64, Exception, ExceptionKind, PyDict, PyFrozenSet, PyInt, PyList, PySet, PyTuple,
    Result, Value, raise,
};

use super::Source;

fn int(n: impl Into<BigInt>) -> Value {
    Value::Int(PyInt::from(n.into()))
}

fn ints(values: impl IntoIterator<Item = i64>) -> Vec<Value> {
    values.into_iter().map(int).collect()
}

fn set(values: impl IntoIterator<Item = i64>) -> PySet {
    PySet::from_values(ints(values)).unwrap()
}

fn range(values: impl IntoIterator<Item = i64>) -> Source {
    Source::values(ints(values))
}

fn show(value: impl Into<Value>) -> String {
    value.into().repr().unwrap()
}

// The reprs of the elements, sorted, since sets iterate in no fixed order.
fn sorted(set: impl IntoIterator<Item = Result<Value>>) -> Vec<String> {
    let mut elements: Vec<String> = set.into_iter().map(|value| show(value.unwrap())).collect();
    elements.sort();
    elements
}

#[test]
fn equal_numbers_are_one_element() {
    let s = PySet::from_values(vec![
        int(1),
        Value::Float(1.0),
        Value::Bool(true),
        Value::Float(2.5),
    ])
    .unwrap();
    assert_eq!(sorted(s.clone()), ["1", "2.5"]);
    assert!(s.contains(&Value::Bool(true)).unwrap());
    assert!(
        s.contains(&Value::Complex(Complex64::new(2.5, 0.0)))
            .unwrap()
    );
}

#[test]
fn operators_combine_elements() {
    let a = set((0..40).step_by(3));
    let b = set((0..40).step_by(4));
    let both = |f: &dyn Fn(&PySet, &PySet) -> PySet| (sorted(f(&a, &b)), sorted(f(&b, &a)));
    let union = both(&|x, y| x.union(&mut [y.clone().into()]).unwrap());
    assert_eq!(union.0, union.1);
    assert_eq!(union.0.len(), 20);
    let common = both(&|x, y| x.intersection(&mut [y.clone().into()]).unwrap());
    assert_eq!(
        common,
        (sorted(set([0, 12, 24, 36])), sorted(set([0, 12, 24, 36])))
    );
    let only = both(&|x, y| x.difference(&mut [y.clone().into()]).unwrap());
    assert_eq!(only.0, sorted(set([3, 6, 9, 15, 18, 21, 27, 30, 33, 39])));
    assert_eq!(only.1, sorted(set([4, 8, 16, 20, 28, 32])));
    let either = both(&|x, y| x.symmetric_difference(y.clone().into()).unwrap());
    assert_eq!(either.0, either.1);
    assert_eq!(either.0.len(), 16);
}

#[test]
fn methods_accept_any_iterable() {
    let a = set((0..40).step_by(3));
    assert_eq!(
        sorted(a.intersection(&mut [range([36, 12, 0, 99, 24])]).unwrap()),
        sorted(set([0, 12, 24, 36]))
    );
    let big = set(0..200);
    assert_eq!(
        sorted(
            set([1, 500, 3])
                .difference(&mut [big.clone().into()])
                .unwrap()
        ),
        ["500"]
    );
    let odd = big.difference(&mut [range((0..200).step_by(2))]).unwrap();
    assert_eq!(sorted(odd), sorted(set((1..200).step_by(2))));
    let union = a
        .union(&mut [range([100, 1]), range([7, 3]), set([64]).into()])
        .unwrap();
    assert_eq!(union.len(), 18);
    assert_eq!(
        sorted(a.symmetric_difference(range([0, 1, 2, 3, 99])).unwrap()),
        sorted(set([
            1, 2, 99, 6, 9, 12, 15, 18, 21, 24, 27, 30, 33, 36, 39
        ]))
    );
}

#[test]
fn in_place_methods_update_the_receiver() {
    let u = set(0..5);
    let dict = PyDict::new();
    for (key, value) in [(10, 1), (9, 2), (-3, 3)] {
        dict.set(int(key), int(value)).unwrap();
    }
    u.update(&mut [dict.into()]).unwrap();
    assert_eq!(sorted(u), sorted(set([0, 1, 2, 3, 4, 9, 10, -3])));

    let d = set(0..10);
    d.difference_update(&mut [range((0..10).step_by(3))])
        .unwrap();
    assert_eq!(sorted(d.clone()), sorted(set([1, 2, 4, 5, 7, 8])));
    d.intersection_update(&mut [range([1, 2, 4, 5, 7])])
        .unwrap();
    assert_eq!(sorted(d.clone()), sorted(set([1, 2, 4, 5, 7])));
    d.symmetric_difference_update(set([1, 100]).into()).unwrap();
    assert_eq!(sorted(d), sorted(set([2, 4, 5, 7, 100])));
}

#[test]
fn pop_removes_each_element_once() {
    let s = set(0..100);
    let mut popped: Vec<String> = (0..100).map(|_| show(s.pop().unwrap())).collect();
    popped.sort();
    assert_eq!(popped, sorted(set(0..100)));
    assert_eq!(
        s.pop().unwrap_err(),
        raise!(KeyError, "pop from an empty set")
    );
}

#[test]
fn frozensets_format_hash_and_nest() {
    let tuple = Value::Tuple(PyTuple::new(ints([1, 2])));
    let mut values = ints([3, 1, 2]);
    values.push(tuple);
    let f = PyFrozenSet::new(values).unwrap();
    assert!(show(f.clone()).starts_with("frozenset({"));
    assert_eq!(sorted(f.clone()), ["(1, 2)", "1", "2", "3"]);
    let forward = PyFrozenSet::new(ints(0..50)).unwrap();
    let backward = PyFrozenSet::new(ints((0..50).rev())).unwrap();
    assert_eq!(forward.hash(), backward.hash());
    let empty = PyFrozenSet::new(Vec::new()).unwrap();
    assert_eq!(show(empty.clone()), "frozenset()");
    assert_eq!(show(PySet::new()), "set()");
    assert!(
        PyFrozenSet::from_source(f.clone().into())
            .unwrap()
            .ptr_eq(&f)
    );

    let one = PyFrozenSet::new(ints([1])).unwrap();
    let nested = PySet::from_values(vec![one.into(), empty.into()]).unwrap();
    assert_eq!(sorted(nested.clone()), ["frozenset()", "frozenset({1})"]);
    assert!(nested.contains(&set([1]).into()).unwrap());
}

#[test]
fn comparisons_test_subsets() {
    let pair = PyFrozenSet::new(ints([2, 1])).unwrap();
    assert!(set([1, 2]).equals(&pair.into()).unwrap());
    assert!(set([1]).less(&set([1, 2]).into()).unwrap());
    assert!(set([1, 2]).greater(&set([1]).into()).unwrap());
    assert!(!set([1]).less(&set([1]).into()).unwrap());
    assert!(set([1, 2]).is_disjoint(range([3])).unwrap());
    assert!(set([1]).is_subset(range(0..3)).unwrap());
    let unhashable = Value::List(PyList::new(Vec::new()));
    let rest = Source::values(vec![int(1), unhashable]);
    assert!(set([1]).is_subset(rest).unwrap());
    assert!(set([1, 5]).is_superset(range([5])).unwrap());
}

#[test]
fn errors_match_cpython() {
    let tuple = Value::Tuple(PyTuple::new(ints([1, 2])));
    assert_eq!(
        set([1]).remove(&tuple).unwrap_err(),
        Exception::raised(ExceptionKind::KeyError, [tuple])
    );
    let own = set([1]);
    assert_eq!(
        own.remove(&own.clone().into()).unwrap_err(),
        Exception::raised(ExceptionKind::KeyError, [set([1]).into()])
    );

    let list = Value::List(PyList::new(Vec::new()));
    assert_eq!(
        set([1]).add(list.clone()).unwrap_err(),
        raise!(
            TypeError,
            "cannot use 'list' as a set element (unhashable type: 'list')"
        )
    );
    let holder = Value::Tuple(PyTuple::new(vec![list.clone()]));
    assert_eq!(
        set([1]).add(holder).unwrap_err(),
        raise!(
            TypeError,
            "cannot use 'tuple' as a set element (unhashable type: 'list')"
        )
    );
    assert_eq!(
        set([1])
            .intersection(&mut [Source::values([list.clone()])])
            .unwrap_err(),
        raise!(TypeError, "unhashable type: 'list'")
    );
    assert_eq!(
        list.hash().unwrap_err(),
        raise!(TypeError, "unhashable type: 'list'")
    );
}

const CHANGED: Exception =
    Exception::new(ExceptionKind::RuntimeError, "set changed during iteration");

#[test]
fn iteration_stops_after_any_change_to_the_elements() {
    let s = set([1, 2]);
    let mut iter = s.clone().into_iter();
    iter.next().unwrap().unwrap();
    s.add(int(3)).unwrap();
    assert_eq!(iter.next().unwrap().unwrap_err(), CHANGED);
    s.discard(&int(3)).unwrap();
    assert_eq!(iter.next().unwrap().unwrap_err(), CHANGED);
    let changes: [fn(&PySet); 4] = [
        |s| {
            s.remove(&int(1)).unwrap();
            s.add(int(5)).unwrap();
        },
        |s| {
            s.pop().unwrap();
            s.add(int(5)).unwrap();
        },
        |s| s.symmetric_difference_update(range([1, 5])).unwrap(),
        |s| {
            s.clear();
            s.update(&mut [range([7, 8])]).unwrap();
        },
    ];
    for change in changes {
        // The change comes at the last element, so only the next step sees it.
        let s = set([1, 2]);
        let mut iter = s.clone().into_iter();
        iter.next().unwrap().unwrap();
        iter.next().unwrap().unwrap();
        change(&s);
        assert_eq!(s.len(), 2);
        assert_eq!(iter.next().unwrap().unwrap_err(), CHANGED);
    }
}

#[test]
fn iteration_continues_past_operations_that_change_nothing() {
    let s = set([1, 2]);
    let mut iter = s.clone().into_iter();
    iter.next().unwrap().unwrap();
    s.add(int(1)).unwrap();
    s.discard(&int(9)).unwrap();
    s.update(&mut [range([2])]).unwrap();
    s.intersection_update(&mut [range([1, 2, 3])]).unwrap();
    s.difference_update(&mut [range([9])]).unwrap();
    s.symmetric_difference_update(range([])).unwrap();
    iter.next().unwrap().unwrap();
    assert!(iter.next().is_none());
    // An ended iteration stays ended after a change.
    s.add(int(3)).unwrap();
    assert!(iter.next().is_none());
    let empty = PySet::new();
    let mut iter = empty.clone().into_iter();
    empty.clear();
    empty
        .difference_update(&mut [Source::fallible(empty.clone())])
        .unwrap();
    empty
        .symmetric_difference_update(Source::fallible(empty.clone()))
        .unwrap();
    assert!(iter.next().is_none());
}

#[test]
fn adding_a_present_element_keeps_the_table() {
    // Three elements fill the smallest table, so making room would grow it.
    let s = set([0, 1, 2]);
    let buckets = s.table().keys.num_buckets();
    s.add(int(0)).unwrap();
    assert_eq!(s.table().keys.num_buckets(), buckets);
}

#[test]
fn in_place_methods_iterate_their_own_receiver() {
    let s = set([1, 2]);
    s.update(&mut [Source::fallible(s.clone())]).unwrap();
    assert_eq!(sorted(s.clone()), ["1", "2"]);
    assert_eq!(
        s.difference_update(&mut [Source::fallible(s.clone())])
            .unwrap_err(),
        CHANGED
    );
    assert_eq!(s.len(), 1);
    s.symmetric_difference_update(Source::fallible(s.clone()))
        .unwrap();
    assert_eq!(show(s), "set()");
}

fn nested(depth: usize) -> Value {
    (0..depth).fold(Value::FrozenSet(PyFrozenSet::default()), |inner, _| {
        Value::FrozenSet(PyFrozenSet::new(vec![inner]).unwrap())
    })
}

#[test]
fn deep_frozensets_compare_without_overflowing_the_stack() {
    let (a, b) = (nested(200_000), nested(200_000));
    assert_eq!(super::equal(&a, &b, true), Some(true));
    assert_eq!(super::equal(&a, &nested(199_999), true), Some(false));
}

#[test]
fn deep_frozensets_hash_and_print_without_a_limit() {
    let depth = 200_000;
    let (a, b) = (nested(depth), nested(depth));
    assert_eq!(a.hash().unwrap(), b.hash().unwrap());
    let s = PySet::from_values(vec![a.clone()]).unwrap();
    assert!(s.contains(&b).unwrap());
    let text = a.repr().unwrap();
    assert_eq!(
        text,
        format!(
            "{}frozenset(){}",
            "frozenset({".repeat(depth),
            "})".repeat(depth)
        )
    );
}

#[test]
fn operands_can_change_the_receiver_while_they_iterate() {
    fn growing(s: &PySet) -> Source {
        let grown = s.clone();
        Source::fallible([1, 2, 3].into_iter().map(move |n| {
            grown.add(int(n + 10))?;
            Ok(int(n))
        }))
    }
    let s = set([1, 2, 3]);
    assert_eq!(
        sorted(s.union(&mut [growing(&s)]).unwrap()),
        ["1", "2", "3"]
    );
    let s = set([1, 2, 3]);
    let found = s.intersection(&mut [growing(&s)]).unwrap();
    assert_eq!(sorted(found), ["1", "2", "3"]);
    let s = set([1, 2, 3]);
    let left = s.difference(&mut [growing(&s)]).unwrap();
    assert_eq!(sorted(left), [""; 0]);
    let s = set([1]);
    let toggled = s.symmetric_difference(growing(&s)).unwrap();
    assert_eq!(sorted(toggled), ["11", "12", "13", "2", "3"]);
    let s = set([1, 2, 3]);
    assert!(s.is_superset(growing(&s)).unwrap());
    let s = set([4]);
    assert!(s.is_disjoint(growing(&s)).unwrap());
    let s = set([1, 2]);
    assert!(!s.is_subset(growing(&s)).unwrap());
    let s = set([1, 2, 3]);
    s.intersection_update(&mut [growing(&s)]).unwrap();
    assert_eq!(sorted(s), ["1", "2", "3"]);
    let s = set([1, 2]);
    let replaced = s.clone();
    let operand = Source::fallible([1, 2].into_iter().map(move |n| {
        if n == 2 {
            replaced.remove(&int(1))?;
            replaced.add(int(3))?;
        }
        Ok(int(n))
    }));
    s.intersection_update(&mut [operand]).unwrap();
    assert_eq!(sorted(s), ["1", "2"]);
}
