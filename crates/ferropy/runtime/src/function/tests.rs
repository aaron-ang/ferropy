use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

use crate::{Class, PyBytes, PyInt, PyList, PyTuple, Value, arguments::Arguments, function, raise};

use super::Function;

fn int(value: i64) -> Value {
    Value::from(PyInt::from(value))
}

fn pair() -> Function {
    Function::new("pair", |arguments| {
        let [a, b] = function::exact("pair", ["a", "b"], arguments)?;
        Ok(Value::from(PyTuple::new(vec![a, b])))
    })
}

fn increment() -> Function {
    Function::new("increment", |arguments| {
        let [n] = function::exact("increment", ["n"], arguments)?;
        Ok(Value::from(n.number()?.integer()? + PyInt::from(1)))
    })
}

#[test]
fn calls_take_and_return_tagged_values() {
    assert_eq!(
        increment().call(&mut [int(1)]).unwrap().repr().unwrap(),
        "2"
    );
}

#[test]
fn calls_check_the_number_of_arguments() {
    assert_eq!(
        increment().call(&mut []).unwrap_err(),
        raise!(
            TypeError,
            "increment() missing 1 required positional argument: 'n'"
        )
    );
}

#[test]
fn functions_compare_by_identity_and_builtins_by_name() {
    let function = increment();
    assert_eq!(function, function.clone());
    assert_ne!(function, increment());
    let builtin = || Function::builtin("len", |_| Ok(Value::None));
    assert_eq!(builtin(), builtin());
    assert_ne!(builtin(), function);
}

#[test]
fn library_functions_compare_by_module_and_name() {
    let library = |module| Function::library(module, "pow", |_| Ok(Value::None));
    assert_eq!(library("math"), library("math"));
    assert_ne!(library("math"), library("builtins"));
    assert_ne!(
        library("math"),
        Function::builtin("pow", |_| Ok(Value::None))
    );
    let hash = |function: &Function| {
        let mut hasher = DefaultHasher::new();
        function.hash(&mut hasher);
        hasher.finish()
    };
    assert_eq!(hash(&library("math")), hash(&library("math")));
}

#[test]
fn dropping_deeply_nested_functions_does_not_recurse() {
    let mut function = increment();
    for _ in 0..1_000_000 {
        let inner = Value::from(function);
        function = Function::new("outer", move |_| Ok(inner.clone()));
    }
    drop(function);
}

#[test]
fn functions_fit_in_a_value_of_three_words() {
    assert_eq!(size_of::<Function>(), 2 * size_of::<usize>());
    assert_eq!(size_of::<Value>(), 3 * size_of::<usize>());
}

#[test]
fn keywords_bind_parameters_after_the_positional_arguments() {
    assert_eq!(
        increment()
            .call_named(&mut [int(1)], &["n"])
            .unwrap()
            .repr()
            .unwrap(),
        "2"
    );
    assert_eq!(
        pair()
            .call_named(&mut [int(1), int(2)], &["b"])
            .unwrap()
            .repr()
            .unwrap(),
        "(1, 2)"
    );
}

#[test]
fn keywords_reject_unknown_repeated_missing_and_passed_names() {
    assert_eq!(
        increment().call_named(&mut [int(1)], &["m"]).unwrap_err(),
        raise!(
            TypeError,
            "increment() got an unexpected keyword argument 'm'"
        )
    );
    assert_eq!(
        pair()
            .call_named(&mut [int(1), int(2)], &["a", "a"])
            .unwrap_err(),
        raise!(
            TypeError,
            "pair got multiple values for keyword argument 'a'"
        )
    );
    assert_eq!(
        pair().call_named(&mut [int(1)], &["b"]).unwrap_err(),
        raise!(
            TypeError,
            "pair() missing 1 required positional argument: 'a'"
        )
    );
    assert_eq!(
        pair()
            .call_named(&mut [int(1), int(2)], &["a"])
            .unwrap_err(),
        raise!(TypeError, "pair() got multiple values for argument 'a'")
    );
}

#[test]
fn merged_arguments_call_with_their_names() {
    let mut arguments = Arguments::new("pair");
    arguments.push(int(1));
    arguments.keyword("b", int(2)).unwrap();
    assert_eq!(
        pair().call_unpacked(arguments).unwrap().repr().unwrap(),
        "(1, 2)"
    );
}

#[test]
fn builtins_without_keywords_reject_them() {
    let abs = Function::builtin("abs", |arguments| {
        let [x] = function::exact("abs", ["x"], function::unnamed("abs", arguments)?)?;
        Ok(x)
    });
    assert_eq!(
        abs.call_named(&mut [int(1)], &["x"]).unwrap_err(),
        raise!(TypeError, "abs() takes no keyword arguments")
    );
    assert_eq!(abs.call(&mut [int(-1)]).unwrap().repr().unwrap(), "-1");
}

#[test]
fn bound_calls_skip_the_object_of_a_builtin() {
    let value = || {
        Function::builtin("value", |arguments| {
            let [value] = function::exact("value", ["value"], arguments)?;
            Ok(value)
        })
    };
    assert_eq!(
        value()
            .call_bound_named(&mut [int(0), int(7)], &["value"])
            .unwrap()
            .repr()
            .unwrap(),
        "7"
    );
    let mut arguments = Arguments::new("value");
    arguments.keyword("value", int(7)).unwrap();
    assert_eq!(
        value()
            .call_bound_unpacked(int(0), arguments)
            .unwrap()
            .repr()
            .unwrap(),
        "7"
    );
}

fn hash_of(function: &Function) -> u64 {
    let mut hasher = DefaultHasher::new();
    function.hash(&mut hasher);
    hasher.finish()
}

fn list() -> Value {
    Value::List(PyList::new(Vec::new()))
}

#[test]
fn binding_a_python_function_passes_the_object_first() {
    let bound = pair().bind(int(1));
    assert_eq!(bound.call(&mut [int(2)]).unwrap().repr().unwrap(), "(1, 2)");
    // A bound method is not a descriptor, so a class that holds it does not bind it again.
    assert_eq!(
        bound
            .call_bound(&mut [int(5), int(2)])
            .unwrap()
            .repr()
            .unwrap(),
        "(1, 2)"
    );
}

#[test]
fn binding_a_builtin_gives_the_builtin() {
    let value = Function::builtin("value", |arguments| {
        let [value] = function::exact("value", ["value"], arguments)?;
        Ok(value)
    });
    let bound = value.bind(int(0));
    assert_eq!(bound, value);
    assert_eq!(bound.class_of(), Class::BuiltinFunction);
    assert_eq!(bound.call(&mut [int(7)]).unwrap().repr().unwrap(), "7");
}

#[test]
fn binding_a_class_gives_the_class() {
    let class = Function::from(Class::Int);
    let bound = class.bind(int(0));
    assert_eq!(bound, class);
    assert_eq!(bound.repr(), "<class 'int'>");
}

#[test]
fn binding_a_bound_method_gives_it_again() {
    let bound = pair().bind(int(1));
    let again = bound.bind(int(9));
    assert_eq!(again, bound);
    assert_eq!(again.call(&mut [int(2)]).unwrap().repr().unwrap(), "(1, 2)");
}

#[test]
fn bound_methods_are_equal_for_the_same_object_and_function() {
    let function = pair();
    let object = list();
    let bound = function.bind(object.clone());
    assert_eq!(bound, function.bind(object.clone()));
    assert_eq!(hash_of(&bound), hash_of(&function.bind(object)));
}

#[test]
fn bound_methods_are_unequal_for_equal_but_different_objects() {
    let function = pair();
    assert_ne!(function.bind(list()), function.bind(list()));
}

#[test]
fn functions_bound_to_a_class_are_equal_for_the_same_class() {
    let function = pair();
    let bound = function.bind(Class::Int.into());
    assert_eq!(bound, function.bind(Class::Int.into()));
    assert_eq!(hash_of(&bound), hash_of(&function.bind(Class::Int.into())));
    assert_ne!(bound, function.bind(Class::Str.into()));
}

#[test]
fn bound_methods_are_unequal_for_other_functions() {
    let object = list();
    assert_ne!(pair().bind(object.clone()), pair().bind(object));
}

#[test]
fn a_bound_method_has_the_method_type_and_repr() {
    let bound = pair().bind(int(1));
    assert_eq!(bound.class_of(), Class::Method);
    assert_eq!(Value::Function(bound.clone()).type_name(), "method");
    assert_eq!(bound.repr(), "<bound method pair>");
}

#[test]
fn a_long_chain_of_bound_methods_drops_without_recursing() {
    let mut function = pair();
    for _ in 0..1_000_000 {
        function = pair().bind(Value::Function(function));
    }
    drop(function);
}

fn append(list: &Value) -> Function {
    Function::builtin_method("append", list.clone(), |_| Ok(Value::None))
}

#[test]
fn methods_of_a_built_in_value_are_equal_for_the_same_value_and_name() {
    let (first, second) = (list(), list());
    assert_eq!(append(&first), append(&first));
    assert_eq!(hash_of(&append(&first)), hash_of(&append(&first)));
    assert_ne!(append(&first), append(&second));
    let extend = Function::builtin_method("extend", first.clone(), |_| Ok(Value::None));
    assert_ne!(append(&first), extend);
    let bytes = |text: &[u8]| {
        let object = Value::Bytes(PyBytes::new(text));
        Function::builtin_method("count", object, |_| Ok(Value::None))
    };
    assert_eq!(bytes(b"a"), bytes(b"a"));
    assert_ne!(bytes(b"a"), bytes(b"b"));
    // Python binds a function, not a method that already holds its value.
    assert_eq!(append(&first).bind(second), append(&first));
}

#[test]
fn class_methods_compare_by_identity_and_bind_to_themselves() {
    let method = || Function::class_method("size", |_| Ok(int(3)));
    let first = method();
    assert_eq!(first, first.clone());
    assert_eq!(hash_of(&first), hash_of(&first.clone()));
    assert_ne!(first, method());
    assert_eq!(first.bind(int(0)), first);
    assert_eq!(first.class_of(), Class::Method);
    assert_eq!(first.repr(), "<bound method size>");
}

#[test]
fn calls_through_a_class_leave_out_the_object_of_a_class_method() {
    let value = Function::class_method("value", |arguments| {
        let [value] = function::exact("value", ["value"], arguments)?;
        Ok(value)
    });
    assert_eq!(
        value
            .call_bound(&mut [int(0), int(7)])
            .unwrap()
            .repr()
            .unwrap(),
        "7"
    );
}
