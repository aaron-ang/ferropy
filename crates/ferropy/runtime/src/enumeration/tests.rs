use std::cell::Cell;

use super::{Member, by_name, by_value, members, repr};
use crate::{
    Description, Exception, Global, Instance, Object, PyInt, PyList, PyTuple, Python, Result, Value,
};

static COLOR: Description = Description {
    name: "Color",
    module: "__main__",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

#[derive(Default)]
struct Color {
    value: Cell<i64>,
}

impl Instance for Color {
    const CLASS: &'static Description = &COLOR;
}

thread_local! {
    static RED: Global<Object<Color>> = const { Global::new() };
    static GREEN: Global<Object<Color>> = const { Global::new() };
}

const MEMBERS: [Member<Color>; 2] = [&RED, &GREEN];

fn store() {
    for (member, value) in MEMBERS.into_iter().zip(1..) {
        let object = Object::new(Color::default());
        object.value.set(value);
        Global::store(member, object);
    }
}

fn find(value: &Value, python: Python) -> Result<i64> {
    let read = |member: &Object<Color>| Ok(Value::from(PyInt::from(member.value.get())));
    by_value(&MEMBERS, &MEMBERS, value, read, python).map(|member| member.value.get())
}

fn message(error: &Exception) -> String {
    error.to_string()
}

#[test]
fn values_find_members() {
    store();
    for python in [Python::V3_12, Python::V3_13] {
        assert_eq!(find(&Value::from(PyInt::from(2)), python).unwrap(), 2);
        assert_eq!(find(&Value::from(true), python).unwrap(), 1);
        assert_eq!(find(&Value::from(2.0), python).unwrap(), 2);
        assert_eq!(find(&Value::from(Global::get(&GREEN)), python).unwrap(), 2);
        let error = find(&Value::from(PyInt::from(3)), python).unwrap_err();
        assert_eq!(message(&error), "ValueError: 3 is not a valid Color");
        // A value without a hash is not an error of its own.
        let list = Value::List(PyList::new(Vec::new()));
        let error = find(&list, python).unwrap_err();
        assert_eq!(message(&error), "ValueError: [] is not a valid Color");
        let error = find(&Value::from(PyTuple::new(vec![list])), python).unwrap_err();
        assert_eq!(message(&error), "ValueError: ([],) is not a valid Color");
    }
}

#[test]
fn names_find_members_and_aliases() {
    store();
    let names = [("RED", &RED), ("GREEN", &GREEN), ("ROUGE", &RED)];
    let found = by_name(&names, "ROUGE").unwrap();
    assert!(found.is(&Global::get(&RED)));
    let error = by_name(&names, "red").unwrap_err();
    assert_eq!(message(&error), "KeyError: 'red'");
}

#[test]
fn passes_give_members_in_order() {
    store();
    assert_eq!(members(&MEMBERS).length(), PyInt::from(2));
    let value = Value::from("a".to_owned());
    assert_eq!(repr("Color", "RED", &value).unwrap(), "<Color.RED: 'a'>");
}
