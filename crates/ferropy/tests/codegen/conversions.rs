use indoc::indoc;

use crate::differential;

#[test]
fn objects_convert_with_their_methods() {
    differential::compare(include_str!("../fixtures/conversions.py"));
}

#[test]
fn objects_convert_raise_what_their_methods_raise() {
    differential::compare_error(include_str!("../fixtures/conversions_raises.py"));
}

#[test]
fn int_converts_text_bytes_and_numbers() {
    differential::compare(include_str!("../fixtures/int_of_text.py"));
}

#[test]
fn int_raise_what_their_text_raises() {
    differential::compare_error(include_str!("../fixtures/int_of_text_raises.py"));
}

#[test]
fn float_converts_text_bytes_and_numbers() {
    differential::compare(include_str!("../fixtures/float_of_text.py"));
}

#[test]
fn float_raises_what_its_text_raises() {
    differential::compare_error(include_str!("../fixtures/float_of_text_raises.py"));
}

#[test]
fn complex_converts_text() {
    differential::compare(include_str!("../fixtures/complex_of_text.py"));
}

#[test]
fn complex_raises_what_its_text_raises() {
    differential::compare_error(include_str!("../fixtures/complex_of_text_raises.py"));
}

#[test]
fn builtins_as_function_values_call_the_methods_of_objects() {
    differential::compare(include_str!("../fixtures/builtin_values.py"));
}

#[test]
fn builtins_as_function_values_that_can_receive_any_object() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        class A:
            def __len__(self) -> int:
                return 1

            def __index__(self) -> int:
                return 1

            def __round__(self) -> int:
                return 1


        def call(function: Callable[[int | A], object], value: int | A) -> object:
            return function(value)


        def pop(function: Callable[[list[int], int | A], int], value: int | A) -> int:
            return function([1, 2], value)


        print(call(round, A()), call(complex, A()), call(int, A()), pop(list.pop, A()))
        stored: Callable[[A], int] = len
        print(stored(A()), sorted([A()], key=float))
    "}), @"
    input.py:23:12: error[unsupported-operation] a builtin as a function value that can receive an object with a `__round__` is not supported
    input.py:23:30: error[unsupported-operation] a builtin as a function value that can receive an object with a `__index__` is not supported
    input.py:23:50: error[unsupported-operation] `int` of a value that is not known to be a number, `str` or `bytes` is not supported
    input.py:23:65: error[unsupported-operation] a builtin as a function value that can receive an object with a `__index__` is not supported
    input.py:24:30: error[unsupported-operation] a builtin as a function value that can receive an object with a `__len__` is not supported
    input.py:25:20: error[unsupported-operation] ordering by the keys that `float` returns with `sorted` is not supported
    ");
}
