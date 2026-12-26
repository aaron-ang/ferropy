use crate::{Generator, PyDict, PyInt, PyList, Python, Result, Value, View, range};

use super::Iterable;

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

// The items of one pass, as the repr of a list of them.
fn items(iterable: &Iterable) -> String {
    let items = iterable
        .iter()
        .collect::<Result<_>>()
        .expect("no item fails");
    Value::List(PyList::new(items))
        .to_str(Python::V3_14)
        .expect("the items have a repr")
}

#[test]
fn each_pass_over_a_list_starts_again_and_sees_its_changes() {
    let list = PyList::new(vec![int(1)]);
    let iterable = Iterable::from(list.clone());
    assert_eq!(items(&iterable), "[1]");
    list.append(int(2));
    assert_eq!(items(&iterable), "[1, 2]");
}

#[test]
fn passes_over_a_generator_share_its_items() {
    let iterable = Iterable::from(Generator::new((1..=3).map(|n| Ok(int(n)))));
    assert!(iterable.iter().next().is_some());
    assert_eq!(items(&iterable), "[2, 3]");
    assert_eq!(items(&iterable), "[]");
}

#[test]
fn each_pass_over_a_range_starts_again() {
    let iterable = Iterable::from(range(PyInt::from(0), PyInt::from(3), 1));
    assert_eq!(items(&iterable), "[0, 1, 2]");
    assert_eq!(items(&iterable), "[0, 1, 2]");
}

#[test]
fn a_string_yields_its_characters() {
    let iterable = Iterable::from("ab".to_owned());
    assert_eq!(items(&iterable), "['a', 'b']");
}

#[test]
fn a_dict_yields_its_keys_and_a_view_its_part() {
    let dict = PyDict::new(Python::V3_14);
    dict.set(int(1), int(2)).expect("an int hashes");
    let values = Iterable::view(dict.clone(), View::Values);
    let iterable = Value::Dict(dict).iterable().expect("a dict is iterable");
    assert_eq!(items(&iterable), "[1]");
    assert_eq!(items(&values), "[2]");
}

#[test]
fn a_boxed_number_is_not_iterable() {
    assert!(int(1).iterable().is_err());
}
