use crate::{PyInt, Value, function, raise};

use super::Function;

fn increment() -> Function {
    Function::new("increment", |arguments| {
        let [n] = function::exact("increment", ["n"], arguments)?;
        Ok(Value::from(n.number()?.integer()? + PyInt::from(1)))
    })
}

#[test]
fn calls_take_and_return_tagged_values() {
    assert_eq!(
        increment()
            .call(&mut [Value::from(PyInt::from(1))])
            .unwrap()
            .repr()
            .unwrap(),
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
