use std::cell::RefCell;

use super::{Attribute, Description, Finalizer, Instance, Object, plain};
use crate::{
    Class, ExceptionKind, Function, PyFrozenSet, PyInt, PyList, PySet, PyTuple, Result, TryTruth,
    Value, function, raise,
};

static NODE: Description = Description {
    name: "Node",
    module: "chain",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

#[derive(Default)]
struct Node {
    next: Attribute<Option<Object<Node>>>,
    items: Attribute<PyList>,
}

impl Instance for Node {
    const CLASS: &'static Description = &NODE;

    fn release(&self, values: &mut Vec<Value>) {
        self.items.release(values);
        self.next.release(values);
    }
}

static LOUD: Description = Description {
    name: "Loud",
    module: "chain",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

thread_local! {
    static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static KEPT: RefCell<Option<Object<Loud>>> = const { RefCell::new(None) };
}

fn log(entry: &'static str) {
    LOG.with_borrow_mut(|log| log.push(entry));
}

fn logged() -> Vec<&'static str> {
    LOG.take()
}

struct Loud {
    name: &'static str,
    keep: bool,
    holds: Attribute<Option<Object<Loud>>>,
    list: Attribute<PyList>,
    finalizer: Finalizer,
}

impl Loud {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            keep: false,
            holds: Attribute::default(),
            list: Attribute::default(),
            finalizer: Finalizer::default(),
        }
    }
}

impl Instance for Loud {
    const CLASS: &'static Description = &LOUD;

    fn release(&self, values: &mut Vec<Value>) {
        self.list.release(values);
        self.holds.release(values);
    }

    fn finalizer(&self) -> Option<&Finalizer> {
        Some(&self.finalizer)
    }

    fn finalize(object: &Object<Self>) -> Result<()> {
        log(object.name);
        // The object is whole while `__del__` runs.
        let _held = object.holds.found();
        if object.keep {
            KEPT.set(Some(object.clone()));
        }
        if let Some(list) = object.list.found() {
            list.append(Value::None);
        }
        Ok(())
    }
}

#[test]
fn a_long_chain_drops_without_recursion() {
    let mut head = Object::new(Node::default());
    for _ in 0..200_000 {
        let node = Object::new(Node::default());
        node.items.set(PyList::new(vec![head.into()]));
        let outer = Object::new(Node::default());
        outer.next.set(Some(node));
        head = outer;
    }
    drop(head);
}

#[test]
fn an_unset_attribute_raises_attribute_error() {
    let node = Object::new(Node::default());
    let error = node.next.get(&NODE, "next").unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::AttributeError);
    assert_eq!(error.message(), "'Node' object has no attribute 'next'");
    node.next.set(None);
    assert_eq!(node.next.get(&NODE, "next"), Ok(None));
    node.next.delete(&NODE, "next").unwrap();
    let error = node.next.delete(&NODE, "next").unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::AttributeError);
}

#[test]
fn a_finalizer_runs_when_the_last_handle_drops() {
    let object = Object::new(Loud::new("a"));
    let alias = object.clone();
    let value = Value::from(object);
    drop(alias);
    assert_eq!(logged(), [""; 0]);
    drop(value);
    assert_eq!(logged(), ["a"]);
}

#[test]
fn a_finalizer_runs_once_for_an_object_it_keeps() {
    drop(Object::new(Loud {
        keep: true,
        ..Loud::new("a")
    }));
    assert_eq!(logged(), ["a"]);
    let kept = KEPT.take().unwrap();
    assert_eq!(kept.name, "a");
    drop(Value::from(kept));
    assert_eq!(logged(), [""; 0]);
}

#[test]
fn an_object_a_container_finalizes_can_be_kept() {
    let object = Object::new(Loud {
        keep: true,
        ..Loud::new("a")
    });
    let held = Object::new(Loud::new("b"));
    object.holds.set(Some(held));
    drop(PyList::new(vec![object.into()]));
    assert_eq!(logged(), ["a"]);
    let kept = KEPT.take().unwrap();
    assert_eq!(kept.holds.found().flatten().unwrap().name, "b");
    drop(kept);
    assert_eq!(logged(), ["b"]);
}

#[test]
fn an_object_is_finalized_before_what_it_holds() {
    let outer = Object::new(Loud::new("outer"));
    let inner = Object::new(Loud::new("inner"));
    inner.holds.set(Some(Object::new(Loud::new("innermost"))));
    outer.holds.set(Some(inner));
    drop(outer);
    assert_eq!(logged(), ["outer", "inner", "innermost"]);
}

// The finalizer appends to the list that is dropping the object.
#[test]
fn a_list_does_not_hold_a_borrow_while_an_element_drops() {
    let index = PyInt::from(0);
    let list = PyList::new(vec![Value::None]);
    let replace: [&dyn Fn(); 3] = [
        &|| list.set(&index, Value::None).unwrap(),
        &|| list.delete(&index).unwrap(),
        &|| drop(list.pop(Some(&index)).unwrap()),
    ];
    for replace in replace {
        let object = Object::new(Loud::new("a"));
        object.list.set(list.clone());
        list.set(&index, object.into()).unwrap();
        let before = list.length();
        replace();
        assert_eq!(logged(), ["a"]);
        assert!(list.length() >= before);
    }
}

#[test]
fn objects_behave_as_values() {
    let object = Object::new(Node::default());
    let value = Value::from(object.clone());
    assert!(TryTruth::try_truth(&value).unwrap());
    assert_eq!(value.type_name(), "Node");
    assert!(value.is_instance(&[Class::Program(Node::CLASS)]));
    assert!(!value.is_instance(&[Class::Program(Loud::CLASS)]));
    assert_eq!(value.clone().object::<Object<Node>>(), Ok(object.clone()));
    let error = value.clone().object::<Object<Loud>>().unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
    assert_eq!(value.equals(&object.clone().into()), Ok(true));
    let other = Value::from(Object::new(Node::default()));
    assert_eq!(value.equals(&other), Ok(false));
    assert_eq!(value.hash(), Value::from(object).hash());
    assert!(value.repr().unwrap().starts_with("<chain.Node object at "));
    assert_eq!(value.to_str(), value.repr());
}

#[test]
fn identity_compares_objects() {
    let object = Object::new(Node::default());
    let same = Value::from(object.clone());
    assert!(Value::from(object).is(&same));
    assert!(!same.is(&Object::new(Node::default()).into()));
    assert!(!same.is(&Value::None));
    assert!(Value::None.is(&Value::None));
}

#[test]
fn a_stale_check_for_none_raises() {
    let object = Object::new(Node::default());
    assert_eq!(super::present(Some(1)), Ok(1));
    assert_eq!(super::absent::<PyInt>(None), Ok(()));
    let filled = super::absent(Some(object)).unwrap_err();
    assert_eq!(filled.kind(), ExceptionKind::TypeError);
    let emptied = super::present(None::<PyInt>).unwrap_err();
    assert_eq!(emptied.kind(), ExceptionKind::TypeError);
}

static LEAF: Description = Description {
    name: "Leaf",
    module: "chain",
    bases: &[&NODE],
    construct: None,
    members: None,
    ..Description::PLAIN
};

#[derive(Default)]
struct Leaf;

impl Instance for Leaf {
    const CLASS: &'static Description = &LEAF;
}

#[test]
fn an_object_is_an_instance_of_the_bases_of_its_class() {
    let leaf = Value::from(Object::new(Leaf));
    assert!(leaf.is_instance(&[Class::Program(&LEAF)]));
    assert!(leaf.is_instance(&[Class::Program(&NODE)]));
    assert!(!leaf.is_instance(&[Class::Program(&LOUD)]));
    let node = Value::from(Object::new(Node::default()));
    assert!(!node.is_instance(&[Class::Program(&LEAF)]));
    // A handle holds objects of its own class only.
    assert!(leaf.object::<Object<Node>>().is_err());
}

static WORD: Description = Description {
    name: "Word",
    module: "chain",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

struct Word {
    text: Value,
}

impl Instance for Word {
    const CLASS: &'static Description = &WORD;

    fn repr(object: &Object<Self>) -> Result<Option<String>> {
        super::text(object.text.clone(), "__repr__").map(Some)
    }
}

#[test]
fn a_value_formats_an_object_with_the_methods_of_its_class() {
    let word = |text| Value::from(Object::new(Word { text }));
    let one = word(Value::Str("one".into()));
    assert_eq!(one.repr().unwrap(), "one");
    assert_eq!(one.to_str().unwrap(), "one");
    let list = Value::from(PyList::new(vec![one]));
    assert_eq!(list.to_str().unwrap(), "[one]");
    let error = word(Value::None).to_str();
    assert_eq!(error.unwrap_err().kind(), ExceptionKind::TypeError);
}

static TAG: Description = Description {
    name: "Tag",
    module: "chain",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

// Equals the integer it holds, raises for 0 and hashes like 1. Comparing it
// clears the set it refers to.
struct Tag {
    number: i64,
    clears: PySet,
}

impl Instance for Tag {
    const CLASS: &'static Description = &TAG;
    const COMPARES: bool = true;

    fn equals(object: &Object<Self>, other: &Value) -> Result<Option<bool>> {
        object.clears.clear();
        match other {
            _ if object.number == 0 => Err(raise!(ValueError, "zero")),
            Value::Int(other) => Ok(Some(*other == PyInt::from(object.number))),
            _ => Ok(None),
        }
    }

    fn hash(_: &Object<Self>) -> Result<Option<PyInt>> {
        Ok(Some(PyInt::from(1)))
    }
}

fn tag(number: i64, clears: &PySet) -> Value {
    let clears = clears.clone();
    Value::from(Object::new(Tag { number, clears }))
}

#[test]
fn containers_compare_with_the_methods_of_a_class() {
    let unused = PySet::new();
    let one = Value::from(PyInt::from(1));
    let list = PyList::new(vec![tag(2, &unused), tag(1, &unused)]);
    assert!(list.contains(&one).unwrap());
    assert!(one.equals(&tag(1, &unused)).unwrap());
    assert!(!tag(1, &unused).equals(&tag(1, &unused)).unwrap());

    let set = PySet::new();
    set.add(one).unwrap();
    assert!(set.contains(&tag(1, &unused)).unwrap());
    assert!(!set.contains(&tag(2, &unused)).unwrap());
    let error = set.contains(&tag(0, &unused)).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    // The lookup starts again in the empty set.
    assert!(!set.contains(&tag(1, &set)).unwrap());
    assert_eq!(set.length(), PyInt::from(0));
}

#[test]
fn deep_frozensets_compare_a_leaf_with_its_method_without_overflowing_the_stack() {
    let unused = PySet::new();
    let nested = |leaf| {
        (0..100_000).fold(leaf, |inner, _| {
            Value::FrozenSet(PyFrozenSet::new(vec![inner]).unwrap())
        })
    };
    let one = nested(Value::from(PyInt::from(1)));
    assert!(nested(tag(1, &unused)).equals(&one).unwrap());
    assert!(!nested(tag(2, &unused)).equals(&one).unwrap());
}

static CALLER: Description = Description {
    name: "Caller",
    module: "calls",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

// A class whose `__call__` returns its object and its argument.
struct Caller;

impl Instance for Caller {
    const CLASS: &'static Description = &CALLER;

    fn callable(_: &Object<Self>) -> Option<Function> {
        Some(Function::new("__call__", |arguments| {
            let [me, n] = function::exact("__call__", ["self", "n"], arguments)?;
            Ok(Value::from(PyTuple::new(vec![me, n])))
        }))
    }
}

#[test]
fn an_object_with_call_calls_through_its_function_with_itself_first() {
    let object = Object::new(Caller);
    let result = Value::from(object.clone())
        .function()
        .unwrap()
        .call(&mut [Value::from(PyInt::from(2))])
        .unwrap();
    let Value::Tuple(items) = result else {
        panic!("the call returned a tuple");
    };
    assert!(items.values()[0].is(&Value::from(object)));
    assert_eq!(items.values()[1].repr().unwrap(), "2");
}

#[test]
fn a_function_of_an_object_is_the_object_again_and_compares_by_it() {
    let object = Value::from(Object::new(Caller));
    let function = object.clone().function().unwrap();
    let tagged = Value::from(function.clone());
    assert!(matches!(tagged, Value::Object(_)));
    assert!(tagged.is(&object));
    assert_eq!(function, object.clone().function().unwrap());
    let other = Value::from(Object::new(Caller)).function().unwrap();
    assert_ne!(function, other);
}

#[test]
fn an_object_without_call_is_not_callable() {
    let expected = raise!(TypeError, "expected a function, got object");
    assert_eq!(Value::Object(plain()).function().unwrap_err(), expected);
    assert_eq!(
        Value::Int(PyInt::from(1)).function().unwrap_err(),
        raise!(TypeError, "expected a function, got int")
    );
}
