use std::convert;

use ferropy_runtime::{
    Class, Complex64, ExceptionKind, Order, PyDict, PyInt, PyList, PyNumber, PySlice, PyTuple,
    Python, Slice, Source, Value, View, fresh, order,
};

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

// Format values for comparison, since `==` on values needs a Python release.
fn repr<const N: usize>(values: [Value; N]) -> [String; N] {
    values.map(|value| value.repr().unwrap())
}

#[test]
fn repr_matches_cpython() {
    let tuple = PyTuple::new(vec![int(1), Value::Str("a".into())]);
    let list = PyList::new(vec![
        int(1),
        Value::Float(2.5),
        Value::Bool(true),
        Value::Str("x".into()),
        Value::None,
        Value::Tuple(tuple),
        Value::List(PyList::default()),
        Value::Dict(PyDict::new()),
    ]);
    assert_eq!(
        list.to_str().unwrap(),
        "[1, 2.5, True, 'x', None, (1, 'a'), [], {}]"
    );
    assert_eq!(PyTuple::new(vec![int(1)]).to_str().unwrap(), "(1,)");
    assert_eq!(PyTuple::new(vec![]).to_str().unwrap(), "()");
    let floats = PyList::new(vec![
        Value::Float(-0.0),
        Value::Float(f64::INFINITY),
        Value::Float(f64::NAN),
        Value::Float(1e16),
        Value::Complex(Complex64::new(0.0, 2.0)),
        Value::Complex(Complex64::new(1.0, -0.0)),
    ]);
    assert_eq!(
        floats.to_str().unwrap(),
        "[-0.0, inf, nan, 1e+16, 2j, (1-0j)]"
    );
}

#[test]
fn lists_alias_and_report_index_errors() {
    let list = PyList::new(vec![int(1), int(2)]);
    let alias = list.clone();
    alias.append(int(3));
    alias.set(&(-1).into(), int(4)).unwrap();
    assert_eq!(list.to_str().unwrap(), "[1, 2, 4]");
    assert_eq!(list.get(&(-3).into()).unwrap().repr().unwrap(), "1");
    for index in [3, -4, i64::MAX, i64::MIN] {
        assert_eq!(
            list.get(&index.into()).unwrap_err().kind(),
            ExceptionKind::IndexError
        );
    }
    assert_eq!(
        repr([list.pop(Some(&0.into())).unwrap(), list.pop(None).unwrap()]),
        ["1", "4"]
    );
    list.pop(None).unwrap();
    assert_eq!(
        list.pop(None).unwrap_err().kind(),
        ExceptionKind::IndexError
    );
    assert_eq!(list.length(), PyInt::from(0));
}

#[test]
fn equality_follows_python() {
    let a = PyList::new(vec![int(1), Value::Float(2.0), Value::Bool(true)]);
    let b = PyList::new(vec![Value::Float(1.0), int(2), int(1)]);
    assert!(a.equals(&b).unwrap());
    assert!(a.contains(&Value::Bool(true)).unwrap());
    let short = PyTuple::new(vec![int(1)]);
    let long = PyTuple::new(vec![int(1), int(2)]);
    assert!(!short.equals(&long).unwrap());
    let x = PyDict::from_pairs(vec![(int(1), Value::Str("a".into()))]).unwrap();
    let y = PyDict::from_pairs(vec![(Value::Float(1.0), Value::Str("a".into()))]).unwrap();
    assert!(x.equals(&y).unwrap());
    y.set(int(2), int(3)).unwrap();
    assert!(!x.equals(&y).unwrap());
}

#[test]
fn nan_matches_only_itself_in_containers() {
    let nan = Value::Float(fresh(f64::INFINITY - f64::INFINITY));
    let other = Value::Float(fresh(f64::INFINITY - f64::INFINITY));
    let list = PyList::new(vec![nan.clone()]);
    assert!(list.equals(&PyList::new(vec![nan.clone()])).unwrap());
    assert!(!list.equals(&PyList::new(vec![other.clone()])).unwrap());
    assert!(list.contains(&nan).unwrap());
    assert!(!list.contains(&other).unwrap());
    assert!(!nan.equals(&nan).unwrap());
    // An untagged NaN is never the same object as anything.
    let untagged = || PyList::new(vec![Value::Float(f64::NAN)]);
    assert!(!untagged().equals(&untagged()).unwrap());
    let dict = PyDict::from_pairs(vec![(nan.clone(), int(1))]).unwrap();
    assert!(dict.contains(&nan).unwrap());
    assert!(!dict.contains(&other).unwrap());
    let tuple = PyTuple::new(vec![nan.clone()]);
    assert!(tuple.contains(&nan).unwrap());
    let z = fresh(Complex64::new(f64::NAN, 1.0));
    let w = fresh(Complex64::new(f64::NAN, 1.0));
    let complexes = PyList::new(vec![Value::Complex(z)]);
    assert!(complexes.contains(&Value::Complex(z)).unwrap());
    assert!(!complexes.contains(&Value::Complex(w)).unwrap());
}

#[test]
fn negation_creates_a_new_object() {
    let nan = fresh(f64::INFINITY - f64::INFINITY);
    let list = PyList::new(vec![Value::Float(nan)]);
    let number = PyNumber::Float(nan);
    let negated: Value = number.clone().negative().negative().into();
    let kept: Value = number.positive().into();
    assert!(!list.contains(&negated).unwrap());
    assert!(list.contains(&kept).unwrap());
}

fn nested(depth: usize) -> PyList {
    (0..depth).fold(PyList::default(), |inner, _| {
        PyList::new(vec![Value::List(inner)])
    })
}

#[test]
fn deep_nesting_compares_without_a_limit() {
    assert!(nested(100_000).equals(&nested(100_000)).unwrap());
    assert!(!nested(100_000).equals(&nested(99_999)).unwrap());
}

#[test]
fn deeply_nested_containers_drop_without_overflow() {
    let depth = 200_000;
    drop(nested(depth));
    let dict = (0..depth).fold(PyDict::new(), |inner, _| {
        PyDict::from_pairs(vec![(int(0), Value::Dict(inner))]).unwrap()
    });
    drop(dict);
    let tuple = (0..depth).fold(PyTuple::new(vec![]), |inner, _| {
        PyTuple::new(vec![Value::Tuple(inner)])
    });
    drop(tuple);
    let mixed = (0..depth).fold(PyList::default(), |inner, _| {
        PyList::new(vec![int(1), Value::List(inner), Value::Str("x".into())])
    });
    drop(mixed);
    let keyed = (0..depth).fold(PyDict::new(), |inner, _| {
        let key = Value::Tuple(PyTuple::new(vec![int(0)]));
        PyDict::from_pairs(vec![(key, Value::Dict(inner))]).unwrap()
    });
    drop(keyed);
}

// Each container is deep enough that the final drop overflows the stack
// unless it releases the elements iteratively.
#[test]
fn dropping_a_shared_handle_keeps_the_elements() {
    let depth = 200_000;
    let list = nested(depth);
    drop(list.clone());
    assert!(list.equals(&nested(depth)).unwrap());
    drop(list);

    let nested_dict = || {
        (0..depth).fold(PyDict::new(), |inner, _| {
            PyDict::from_pairs(vec![(int(0), Value::Dict(inner))]).unwrap()
        })
    };
    let dict = nested_dict();
    drop(dict.clone());
    assert!(dict.equals(&nested_dict()).unwrap());
    drop(dict);

    let tuple = nested_tuple(depth, int(0));
    drop(tuple.clone());
    assert!(tuple.equals(&nested_tuple(depth, int(0))).unwrap());
    drop(tuple);

    let inner = PyList::new(vec![int(1), Value::Dict(PyDict::new())]);
    drop(PyTuple::new(vec![Value::List(inner.clone())]));
    assert_eq!(repr([Value::List(inner)]), ["[1, {}]"]);
}

// Nest `depth` tuples inside one another around `innermost`.
fn nested_tuple(depth: usize, innermost: Value) -> Value {
    (0..depth).fold(innermost, |inner, _| {
        Value::Tuple(PyTuple::new(vec![inner]))
    })
}

#[test]
fn deeply_nested_keys_hash_without_overflow() {
    let depth = 200_000;
    let key = nested_tuple(depth, Value::Tuple(PyTuple::new(vec![])));
    let dict = PyDict::from_pairs(vec![(key.clone(), int(1))]).unwrap();
    assert!(dict.contains(&key).unwrap());
    assert_eq!(repr([dict.get(key).unwrap()]), ["1"]);
    // Tuples nested before other elements must resume each enclosing tuple.
    let leading = (0..depth).fold(int(0), |inner, i| {
        Value::Tuple(PyTuple::new(vec![inner, int(i64::from(i % 2 == 0))]))
    });
    dict.set(leading.clone(), int(2)).unwrap();
    assert_eq!(repr([dict.get(leading).unwrap()]), ["2"]);
    let unhashable = nested_tuple(depth, Value::List(PyList::default()));
    let error = dict.set(unhashable, int(2)).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "cannot use 'tuple' as a dict key (unhashable type: 'list')"
        )
    );
}

#[test]
fn deeply_nested_keys_compare_without_overflow() {
    let depth = 200_000;
    let trailing = || nested_tuple(depth, int(1));
    let dict = PyDict::from_pairs(vec![(trailing(), int(1))]).unwrap();
    assert_eq!(repr([dict.get(trailing()).unwrap()]), ["1"]);
    let leading = || {
        (0..depth).fold(int(0), |inner, _| {
            Value::Tuple(PyTuple::new(vec![inner, Value::Str("x".into())]))
        })
    };
    dict.set(leading(), int(2)).unwrap();
    assert_eq!(repr([dict.get(leading()).unwrap()]), ["2"]);
    assert_eq!(dict.length(), PyInt::from(2i64));
    // These keys differ only deep inside.
    let pair = |inner: Vec<Value>| nested_tuple(depth, Value::Tuple(PyTuple::new(inner)));
    let one = || Value::Tuple(PyTuple::new(vec![int(1)]));
    dict.set(pair(vec![one(), int(2)]), int(3)).unwrap();
    let split = Value::Tuple(PyTuple::new(vec![int(1), int(2)]));
    assert!(!dict.contains(&pair(vec![split])).unwrap());
    assert!(dict.contains(&pair(vec![one(), int(2)])).unwrap());
}

#[test]
fn self_containing_containers_raise_recursion_error() {
    let cyclic = || {
        let list = PyList::new(vec![int(1)]);
        list.append(Value::List(list.clone()));
        list
    };
    let a = cyclic();
    assert!(a.equals(&a).unwrap());
    let error = a.equals(&cyclic()).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::RecursionError,
            "maximum recursion depth exceeded in comparison"
        )
    );
    let error = a.contains(&Value::List(cyclic())).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::RecursionError);
    let dict = || {
        let dict = PyDict::new();
        dict.set(int(1), Value::Dict(dict.clone())).unwrap();
        dict
    };
    let error = dict().equals(&dict()).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::RecursionError);
    // A long cycle raises too, once the stack has repeated its period.
    let ring = || {
        let innermost = PyList::default();
        let outer = (0..100).fold(innermost.clone(), |inner, _| {
            PyList::new(vec![Value::List(inner)])
        });
        innermost.append(Value::List(outer.clone()));
        outer
    };
    let error = ring().equals(&ring()).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::RecursionError);
    // So does a cycle that starts below acyclic nesting, through a tuple.
    let prefixed = || {
        (0..70).fold(Value::List(ring()), |inner, _| {
            Value::Tuple(PyTuple::new(vec![int(0), inner]))
        })
    };
    let error = prefixed().equals(&prefixed()).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::RecursionError);
    // The same pair met again in sequence, rather than nested, is not a cycle.
    let shared = cyclic();
    let twice = || {
        PyList::new(vec![
            Value::List(shared.clone()),
            Value::List(shared.clone()),
        ])
    };
    assert!(twice().equals(&twice()).unwrap());
}

#[test]
fn dict_keys_collide_across_numeric_kinds() {
    let dict = PyDict::from_pairs(vec![
        (int(1), Value::Str("a".into())),
        (Value::Bool(true), Value::Str("b".into())),
        (Value::Float(1.0), Value::Str("c".into())),
        (
            Value::Complex(Complex64::new(1.0, 0.0)),
            Value::Str("d".into()),
        ),
    ])
    .unwrap();
    assert_eq!(dict.to_str().unwrap(), "{1: 'd'}");
    let key = PyTuple::new(vec![int(1), int(2)]);
    dict.set(Value::Tuple(key), Value::List(PyList::default()))
        .unwrap();
    assert_eq!(dict.to_str().unwrap(), "{1: 'd', (1, 2): []}");
    let error = dict.get(Value::Str("word".into())).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (ExceptionKind::KeyError, "'word'")
    );
    let error = dict
        .set(Value::List(PyList::default()), int(0))
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "cannot use 'list' as a dict key (unhashable type: 'list')"
        )
    );
    assert_eq!(
        dict.get_or(Value::Float(2.0), int(7))
            .unwrap()
            .repr()
            .unwrap(),
        "7"
    );
}

#[test]
fn integer_keys_match_across_the_inline_boundary() {
    let dict = PyDict::new();
    let big = PyInt::from(i64::MAX) + PyInt::from(1);
    dict.set(Value::Int(big.clone()), int(1)).unwrap();
    dict.set(Value::Float(2.0_f64.powi(63)), int(2)).unwrap();
    assert_eq!(dict.length(), PyInt::from(1));
    assert_eq!(repr([dict.get(Value::Int(big.clone())).unwrap()]), ["2"]);
    dict.set(Value::Int(big - PyInt::from(1)), int(3)).unwrap();
    assert_eq!(repr([dict.get(int(i64::MAX)).unwrap()]), ["3"]);
}

#[test]
fn dict_iteration_detects_size_changes() {
    let dict = PyDict::from_pairs(vec![(int(1), int(2)), (int(3), int(4))]).unwrap();
    let mut items = dict.view(View::Items);
    assert_eq!(items.next().unwrap().unwrap().to_str().unwrap(), "(1, 2)");
    dict.set(int(1), int(5)).unwrap();
    assert_eq!(items.next().unwrap().unwrap().to_str().unwrap(), "(3, 4)");
    dict.set(int(6), int(7)).unwrap();
    let error = items.next().unwrap().unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::RuntimeError);
}

#[test]
fn tuples_unpack_exactly() {
    let tuple = PyTuple::new(vec![int(1), int(2), int(3)]);
    let [a, _, c] = tuple.unpack().unwrap();
    assert_eq!(repr([a, c]), ["1", "3"]);
    let error = tuple.unpack::<2>().unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::ValueError,
            "too many values to unpack (expected 2, got 3)"
        )
    );
}

#[test]
fn unboxing_checks_the_kind() {
    assert_eq!(
        int(1).string().unwrap_err().kind(),
        ExceptionKind::TypeError
    );
    assert!(Value::Bool(true).number().is_ok());
}

#[test]
fn values_unpack_tuples_and_lists() {
    let [a, b] = Value::List(PyList::new(vec![int(1), int(2)]))
        .unpack()
        .unwrap();
    assert_eq!(repr([a, b]), ["1", "2"]);
    let error = Value::List(PyList::new(vec![int(1)]))
        .unpack::<2>()
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::ValueError,
            "not enough values to unpack (expected 2, got 1)"
        )
    );
    let [a, b] = Value::Str("ab".into()).unpack().unwrap();
    assert_eq!(repr([a, b]), ["'a'", "'b'"]);
    // The message counts only sized containers, so not strings.
    let error = Value::Str("abc".into()).unpack::<2>().unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::ValueError,
            "too many values to unpack (expected 2)"
        )
    );
    let dict = PyDict::from_pairs(vec![(int(1), int(10)), (int(2), int(20))]).unwrap();
    let [a, b] = Value::Dict(dict).unpack().unwrap();
    assert_eq!(repr([a, b]), ["1", "2"]);
    let error = int(1).unpack::<2>().unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "cannot unpack non-iterable int object"
        )
    );
}

#[test]
fn truthiness_follows_python() {
    for (value, truth) in [
        (PyNumber::from(false), false),
        (PyNumber::from(PyInt::from(0)), false),
        (PyNumber::from(PyInt::from(-3)), true),
        (PyNumber::from(-0.0), false),
        (PyNumber::from(f64::NAN), true),
        (PyNumber::from(Complex64::new(0.0, 0.0)), false),
        (PyNumber::from(Complex64::new(0.0, 1.0)), true),
    ] {
        assert_eq!(value.truth(), truth, "{value}");
    }
}

#[test]
fn self_containing_containers_repr_once() {
    let list = PyList::new(vec![int(1)]);
    list.append(Value::List(list.clone()));
    assert_eq!(list.to_str().unwrap(), "[1, [...]]");
    let dict = PyDict::new();
    dict.set(int(1), Value::Dict(dict.clone())).unwrap();
    assert_eq!(dict.to_str().unwrap(), "{1: {...}}");
    // The guard only covers the container being formatted.
    let inner = PyList::new(vec![int(2)]);
    let outer = PyList::new(vec![Value::List(inner.clone()), Value::List(inner)]);
    assert_eq!(outer.to_str().unwrap(), "[[2], [2]]");
}

#[test]
fn list_iteration_observes_mutation() {
    let list = PyList::new(vec![int(1), int(2)]);
    let mut seen = Vec::new();
    for item in list.clone() {
        if seen.is_empty() {
            list.append(int(3));
        }
        seen.push(item.to_str().unwrap());
    }
    assert_eq!(seen, ["1", "2", "3"]);
    let mut items = list.clone().into_iter();
    while items.next().is_some() {}
    list.append(int(4));
    assert!(items.next().is_none());
    let tuple = PyTuple::new(vec![int(4), int(5)]);
    let items = tuple.into_iter().map(|v| v.to_str().unwrap());
    assert_eq!(items.collect::<Vec<_>>(), ["4", "5"]);
}

#[test]
fn optional_values_box_unbox_and_test() {
    let missing: Option<PyInt> = None;
    assert!(Value::from(missing).is_none());
    let present = Value::from(Some(PyInt::from(0)));
    assert_eq!(present.repr().unwrap(), "0");
    assert!(!present.truth());
    let unboxed = present.clone().optional(Value::number).unwrap();
    assert!(unboxed.is_some());
    assert!(Value::None.optional(Value::number).unwrap().is_none());
    let error = Value::Str("a".into()).optional(Value::number).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    for (value, truth) in [
        (Value::None, false),
        (Value::Str(String::new()), false),
        (Value::Str("a".into()), true),
        (Value::List(PyList::default()), false),
        (Value::Tuple(PyTuple::new(vec![int(0)])), true),
        (Value::Float(-0.0), false),
    ] {
        assert_eq!(value.truth(), truth, "{}", value.repr().unwrap());
    }
}

#[test]
fn isinstance_follows_the_class_hierarchy() {
    use ferropy_runtime::Class;
    assert!(Value::Bool(true).is_instance(&[Class::Int]));
    assert!(!int(1).is_instance(&[Class::Bool]));
    assert!(!int(1).is_instance(&[Class::Float]));
    assert!(Value::Str("a".into()).is_instance(&[Class::Int, Class::Str]));
    assert!(!Value::None.is_instance(&[Class::Int, Class::Str]));
}

// CPython stops near 1,000 levels on 3.11, 10,000 on 3.12 and 3.13, and at
// its native stack from 3.14. Native code has no limit.
const DEEP: usize = 200_000;

#[test]
fn deep_repr_str_and_format_have_no_limit() {
    let list = nested(DEEP);
    let text = list.to_str().unwrap();
    assert_eq!(
        text,
        format!("{}{}", "[".repeat(DEEP + 1), "]".repeat(DEEP + 1))
    );
    let tuple = nested_tuple(DEEP, int(0));
    let text = tuple.repr().unwrap();
    assert_eq!(text, format!("{}0{}", "(".repeat(DEEP), ",)".repeat(DEEP)));
    assert_eq!(tuple.format("", Python::V3_14).unwrap(), text);
    assert_eq!(tuple.to_str().unwrap(), text);
    let dict = (0..DEEP).fold(PyDict::new(), |inner, _| {
        PyDict::from_pairs(vec![(int(0), Value::Dict(inner))]).unwrap()
    });
    let text = dict.to_str().unwrap();
    assert_eq!(
        text,
        format!("{}{{}}{}", "{0: ".repeat(DEEP), "}".repeat(DEEP))
    );
    let error = PyDict::new().get(tuple).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::KeyError);
    assert!(error.message().starts_with("(((") && error.message().ends_with(",),),)"));
}

#[test]
fn deep_ordering_has_no_limit() {
    let pair = |last: i64| Value::List(PyList::new(vec![Value::List(nested(DEEP)), int(last)]));
    let (low, high) = (pair(1), pair(2));
    let ordered = order::sorted([high.clone(), low.clone()].map(Ok), false).unwrap();
    let expected = PyList::new(vec![low.clone(), high.clone()]);
    assert_eq!(repr([Value::List(ordered)]), repr([Value::List(expected)]));
    let largest = order::max([low, high.clone()].map(Ok)).unwrap();
    assert_eq!(repr([largest]), repr([high]));
    let ordered = order::sorted(
        [nested_tuple(DEEP, int(2)), nested_tuple(DEEP, int(1))].map(Ok),
        false,
    )
    .unwrap();
    let text = repr([Value::List(ordered)]).concat();
    assert!(text.find('1') < text.find('2'));
    let (Value::Tuple(a), Value::Tuple(b)) =
        (nested_tuple(DEEP, int(1)), nested_tuple(DEEP, int(2)))
    else {
        unreachable!("nested tuples are tuples")
    };
    assert!(a.compare(&b, Order::Lt).unwrap());
}

#[test]
fn slices_clamp_bounds_as_cpython_does() {
    let list = PyList::new((0..5).map(int).collect());
    let big = || Some("1180591620717411303424".parse::<PyInt>().unwrap());
    let slice = |start: Option<PyInt>, stop: Option<PyInt>, step: Option<i64>| {
        Slice::new(start, stop, step.map(PyInt::from)).unwrap()
    };
    let cases = [
        (slice(None, None, Some(i64::MIN)), "[4]"),
        (slice(big().map(|n| -n), big(), None), "[0, 1, 2, 3, 4]"),
        (slice(big(), None, Some(-1)), "[4, 3, 2, 1, 0]"),
        (slice(big().map(|n| -n), None, Some(-1)), "[]"),
        (slice(Some(1.into()), Some((-1).into()), Some(2)), "[1, 3]"),
    ];
    for (slice, expected) in cases {
        assert_eq!(list.slice(slice).to_str().unwrap(), expected);
    }
    let error = Slice::new(None, None, Some(0.into())).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (ExceptionKind::ValueError, "slice step cannot be zero")
    );
}

#[test]
fn slice_assignment_reads_its_values_first() {
    let list = PyList::new((0..5).map(int).collect());
    let middle = Slice::new(Some(1.into()), Some(3.into()), None).unwrap();
    list.assign_slice(middle, Value::List(list.clone()))
        .unwrap();
    assert_eq!(list.to_str().unwrap(), "[0, 0, 1, 2, 3, 4, 3, 4]");
    let every_other = Slice::new(None, None, Some(2.into())).unwrap();
    let error = list
        .assign_slice(every_other, Value::Str("ab".into()))
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::ValueError,
            "attempt to assign sequence of size 2 to extended slice of size 4"
        )
    );
}

#[test]
fn lists_extend_in_place() {
    let list = PyList::new(vec![int(1)]);
    list.extend(Source::from(list.clone())).unwrap();
    list.extend(Source::from_value(Value::Str("ab".into())).unwrap())
        .unwrap();
    assert_eq!(list.to_str().unwrap(), "[1, 1, 'a', 'b']");
    let Err(error) = Source::from_value(int(1)) else {
        panic!("an int is not iterable");
    };
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (ExceptionKind::TypeError, "'int' object is not iterable")
    );
}

#[test]
fn deletion_matches_cpython() {
    let list = PyList::new((0..8).map(int).collect());
    let big = || Some("1180591620717411303424".parse::<PyInt>().unwrap());
    list.delete_slice(Slice::new(None, None, Some(i64::MIN.into())).unwrap());
    list.delete_slice(Slice::new(big().map(|n| -n), Some(1.into()), None).unwrap());
    list.delete_slice(Slice::new(big(), None, Some((-3).into())).unwrap());
    assert_eq!(list.to_str().unwrap(), "[1, 2, 4, 5]");
    list.delete(&(-3).into()).unwrap();
    let error = list.delete(&3.into()).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::IndexError,
            "list assignment index out of range"
        )
    );
    assert_eq!(list.to_str().unwrap(), "[1, 4, 5]");

    let dict = PyDict::new();
    for n in 0..3 {
        dict.set(int(n), int(n * 10)).unwrap();
    }
    dict.delete(int(1)).unwrap();
    dict.set(int(1), int(5)).unwrap();
    assert_eq!(dict.to_str().unwrap(), "{0: 0, 2: 20, 1: 5}");
    let error = dict.delete(int(7)).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (ExceptionKind::KeyError, "7")
    );
}

#[test]
fn values_unpack_around_a_starred_target() {
    let list = || Value::List(PyList::new(vec![int(1), int(2), int(3), int(4)]));
    let ([a], rest, [b]) = list().unpack_starred().unwrap();
    assert_eq!(repr([a, Value::List(rest), b]), ["1", "[2, 3]", "4"]);
    let ([], rest, [a, b, c, d]) = list().unpack_starred().unwrap();
    assert_eq!(repr([Value::List(rest), a, d]), ["[]", "1", "4"]);
    assert_eq!(repr([b, c]), ["2", "3"]);
    let ([a], rest, []) = Value::Str("xyz".into()).unpack_starred().unwrap();
    assert_eq!(repr([a, Value::List(rest)]), ["'x'", "['y', 'z']"]);
    let error = Value::Tuple(PyTuple::new(vec![int(1)]))
        .unpack_starred::<1, 2>()
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::ValueError,
            "not enough values to unpack (expected at least 3, got 1)"
        )
    );
    let error = int(1).unpack_starred::<1, 0>().unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "cannot unpack non-iterable int object"
        )
    );
}

#[test]
fn starred_values_yield_their_elements() {
    let show = |values: Vec<Value>| Value::List(PyList::new(values)).repr().unwrap();
    let tuple = Value::Tuple(PyTuple::new(vec![int(1), int(2)]));
    assert_eq!(show(tuple.starred().unwrap()), "[1, 2]");
    let list = PyList::new(vec![int(3)]);
    let elements = Value::List(list.clone()).starred().unwrap();
    list.append(int(4));
    assert_eq!(show(elements), "[3]");
    let dict = PyDict::from_pairs(vec![(int(5), int(50))]).unwrap();
    assert_eq!(show(Value::Dict(dict).starred().unwrap()), "[5]");
    assert_eq!(
        show(Value::Str("ab".into()).starred().unwrap()),
        "['a', 'b']"
    );
    let error = int(1).starred().unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "Value after * must be an iterable, not int"
        )
    );
}

#[test]
fn sorting_self_containing_lists_raises_recursion_error() {
    let list = |values| Value::List(PyList::new(values));
    let cyclic = |wrap: fn(Value) -> Value| {
        let inner = PyList::new(vec![int(1)]);
        inner.append(wrap(Value::List(inner.clone())));
        Value::List(inner)
    };
    let tuple = |value| Value::Tuple(PyTuple::new(vec![value]));
    for wrap in [convert::identity, tuple] {
        let error = order::sorted([cyclic(wrap), cyclic(wrap)].map(Ok), false).unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::RecursionError);
    }
    for wrap in [convert::identity, tuple] {
        let b = PyList::new(Vec::new());
        let a = PyList::new(vec![wrap(Value::List(b.clone())), int(1)]);
        b.append(wrap(Value::List(a.clone())));
        assert_eq!(
            a.compare(&b, Order::Lt).unwrap_err().kind(),
            ExceptionKind::RecursionError
        );
    }
    let same = cyclic(convert::identity);
    assert!(order::sorted([same.clone(), same.clone()].map(Ok), false).is_ok());
    assert!(order::sorted([list(vec![same.clone()]), list(vec![same])].map(Ok), false).is_ok());
}

#[test]
fn sorting_reports_the_first_unordered_pair() {
    let list = |values| Value::List(PyList::new(values));
    let dict = Value::Dict(PyDict::new());
    let error = order::sorted([dict.clone(), dict.clone()].map(Ok), false).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "'<' not supported between instances of 'dict' and 'dict'"
        )
    );
    let nested = |value| list(vec![list(vec![value])]);
    let error = order::sorted([nested(Value::None), nested(int(1))].map(Ok), false).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "'<' not supported between instances of 'int' and 'NoneType'"
        )
    );
    assert!(order::sorted([list(vec![dict.clone()]), list(vec![dict])].map(Ok), false).is_ok());
}

#[test]
fn sorting_stops_at_a_nan_without_an_identity_at_any_depth() {
    let list = |values| Value::List(PyList::new(values));
    let nan = || Value::Float(fresh(f64::INFINITY - f64::INFINITY));
    let deep = |last| list(vec![list(vec![list(vec![nan()])]), int(last)]);
    let ordered = order::sorted([deep(2), deep(1)].map(Ok), false).unwrap();
    let text = Value::List(ordered).repr().unwrap();
    assert!(text.find('2') < text.find('1'), "{text}");
}

#[test]
fn ordering_continues_from_the_first_unequal_pair() {
    let list = |values| PyList::new(values);
    let tuple = |values| Value::Tuple(PyTuple::new(values));
    let lt = |a: Vec<Value>, b: Vec<Value>| list(a).compare(&list(b), Order::Lt);
    assert!(lt(vec![tuple(vec![int(1)])], vec![tuple(vec![int(1), int(2)])]).unwrap());
    let short = Value::List(list(vec![int(1)]));
    let long = Value::List(list(vec![int(1), int(2)]));
    assert!(lt(vec![tuple(vec![short.clone()])], vec![tuple(vec![long])]).unwrap());
    let dict = |value| Value::Dict(PyDict::from_pairs(vec![(int(1), value)]).unwrap());
    for (low, high) in [(int(1), int(2)), (tuple(vec![int(1)]), tuple(vec![int(2)]))] {
        let error = lt(vec![dict(low)], vec![dict(high)]).unwrap_err();
        assert_eq!(
            (error.kind(), error.message().as_str()),
            (
                ExceptionKind::TypeError,
                "'<' not supported between instances of 'dict' and 'dict'"
            )
        );
    }
    let error = lt(
        vec![tuple(vec![short])],
        vec![tuple(vec![tuple(vec![int(1)])])],
    )
    .unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::TypeError,
            "'<' not supported between instances of 'list' and 'tuple'"
        )
    );
}

#[test]
fn dict_update_pairs_stop_at_a_bad_item_and_keep_the_entries_before() {
    let dict = PyDict::new();
    let good = Value::Tuple(PyTuple::new(vec![int(1), int(2)]));
    let long = Value::Tuple(PyTuple::new(vec![int(3), int(4), int(5)]));
    let error = dict
        .update_pairs(Source::values(vec![good.clone(), long]))
        .unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    assert_eq!(dict.length().to_string(), "1");

    let error = dict
        .update_pairs(Source::values(vec![good, int(6)]))
        .unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(dict.length().to_string(), "1");
}

#[test]
fn a_reversed_view_survives_popitem_and_an_insert_of_the_same_size() {
    let dict =
        PyDict::from_pairs(vec![(int(1), int(1)), (int(2), int(2)), (int(3), int(3))]).unwrap();
    let mut reversed = dict.reversed(View::Keys);
    assert!(reversed.next().is_some());
    dict.popitem().unwrap();
    dict.set(int(9), int(9)).unwrap();
    // The documentation leaves the result open, so this only checks that
    // the iteration does not panic. A consumer stops at the first error.
    for item in reversed {
        if item.is_err() {
            break;
        }
    }
}

#[test]
fn popitem_empties_a_large_dict() {
    let entries = 200_000;
    let dict = PyDict::from_pairs((0..entries).map(|n| (int(n), int(n))).collect()).unwrap();
    for _ in 0..entries {
        dict.popitem().unwrap();
    }
    assert!(dict.popitem().is_err());
}

#[test]
fn py_slice_attributes_indices_repr_and_comparisons() {
    let s = PySlice::new(int(1), int(5), int(2));
    assert_eq!(s.start().to_str().unwrap(), "1");
    assert_eq!(s.stop().to_str().unwrap(), "5");
    assert_eq!(s.step().to_str().unwrap(), "2");
    assert_eq!(s.to_str().unwrap(), "slice(1, 5, 2)");
    assert_eq!(
        s.indices(&PyInt::from(10)).unwrap().to_str().unwrap(),
        "(1, 5, 2)"
    );
    assert_eq!(
        s.indices(&PyInt::from(3)).unwrap().to_str().unwrap(),
        "(1, 3, 2)"
    );
    assert_eq!(
        s.indices(&PyInt::from(-1)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );

    let zero = PySlice::new(int(1), int(5), int(0));
    assert_eq!(
        zero.indices(&PyInt::from(10)).unwrap_err().kind(),
        ExceptionKind::ValueError
    );
    assert_eq!(
        zero.to_slice().unwrap_err().kind(),
        ExceptionKind::ValueError
    );

    let bad = PySlice::new(Value::Str("a".into()), int(5), int(1));
    assert_eq!(bad.to_slice().unwrap_err().kind(), ExceptionKind::TypeError);
    assert_eq!(
        bad.indices(&PyInt::from(5)).unwrap_err().kind(),
        ExceptionKind::TypeError
    );

    // Equality, ordering, and hashing.
    let s1 = PySlice::new(int(1), int(2), Value::None);
    let s2 = PySlice::new(int(1), int(2), Value::None);
    let s3 = PySlice::new(int(1), int(3), Value::None);
    assert!(s1.equals(&s2).unwrap());
    assert!(!s1.equals(&s3).unwrap());
    assert!(s1.compare(&s3, Order::Lt).unwrap());
    let a = Value::Slice(s1);
    let b = Value::Slice(s2);
    PyList::new(vec![a.clone(), b.clone()]).sort(false).unwrap();
    let c = Value::Slice(s3);
    assert!(a.equals(&b).unwrap());
    assert!(!a.equals(&c).unwrap());
    assert_eq!(a.hash().unwrap(), b.hash().unwrap());

    let unhashable = Value::Slice(PySlice::new(
        Value::List(PyList::new(vec![])),
        int(2),
        Value::None,
    ));
    assert_eq!(
        unhashable.hash().unwrap_err().kind(),
        ExceptionKind::TypeError
    );

    // Class::Slice calls.
    assert_eq!(
        Class::Slice.call(&mut []).unwrap_err().kind(),
        ExceptionKind::TypeError
    );
    assert_eq!(
        Class::Slice.call(&mut [int(3)]).unwrap().repr().unwrap(),
        "slice(None, 3, None)"
    );
    assert_eq!(
        Class::Slice
            .call(&mut [int(1), int(3)])
            .unwrap()
            .repr()
            .unwrap(),
        "slice(1, 3, None)"
    );
    assert_eq!(
        Class::Slice
            .call(&mut [int(1), int(3), int(2)])
            .unwrap()
            .repr()
            .unwrap(),
        "slice(1, 3, 2)"
    );
    assert_eq!(
        Class::Slice
            .call(&mut [int(1), int(2), int(3), int(4)])
            .unwrap_err()
            .kind(),
        ExceptionKind::TypeError
    );

    // Value::item / set_item / delete_item with Value::Slice.
    let list = Value::List(PyList::new(vec![int(10), int(20), int(30), int(40)]));
    let cut = Value::Slice(PySlice::new(int(1), int(3), Value::None));
    assert_eq!(list.item(cut.clone()).unwrap().repr().unwrap(), "[20, 30]");
    list.set_item(cut.clone(), Value::List(PyList::new(vec![int(99)])))
        .unwrap();
    assert_eq!(list.repr().unwrap(), "[10, 99, 40]");
    list.delete_item(Value::Slice(PySlice::new(int(0), int(1), Value::None)))
        .unwrap();
    assert_eq!(list.repr().unwrap(), "[99, 40]");
}
