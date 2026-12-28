use indoc::indoc;

use crate::{differential, support::Program};

#[test]
fn truth_and_length_of_objects_call_their_methods() {
    differential::compare(include_str!("../fixtures/protocols_truth.py"));
}

#[test]
fn truth_and_length_raise_what_their_methods_raise() {
    differential::compare_error(include_str!("../fixtures/protocols_truth_raises.py"));
}

#[test]
fn temporaries_of_a_class_with_subclasses_call_their_methods() {
    differential::compare(include_str!("../fixtures/protocols_temporaries.py"));
}

#[test]
fn iteration_over_objects_calls_their_methods() {
    differential::compare(include_str!("../fixtures/iteration_methods.py"));
}

#[test]
fn starred_arguments_take_the_items_of_objects() {
    differential::compare(include_str!("../fixtures/iteration_argument_types.py"));
}

#[test]
fn starred_arguments_iterate_objects_when_python_does() {
    differential::compare(include_str!("../fixtures/iteration_argument_order.py"));
}

#[test]
fn iteration_errors_leave_the_iterator_as_its_methods_left_it() {
    differential::compare(include_str!("../fixtures/iteration_errors.py"));
}

#[test]
fn calls_of_objects_call_their_methods() {
    differential::compare_since("3.12", include_str!("../fixtures/call_methods.py"));
}

#[test]
fn objects_of_other_modules_are_called() {
    differential::compare(Program::fixture("call_modules", "input.py"));
}

#[test]
fn an_error_from_call_propagates_out_of_the_call() {
    differential::compare_error(indoc! {"
        class Failing:
            def __call__(self, n: int) -> int:
                raise ValueError('bad', n)


        print(Failing()(1))
    "});
}

#[test]
fn an_error_from_iter_propagates_out_of_the_loop() {
    differential::compare_error(indoc! {"
        class Broken:
            def __iter__(self) -> 'Broken':
                raise KeyError('no iterator')

            def __next__(self) -> int:
                return 0


        for value in Broken():
            print(value)
    "});
}

#[test]
fn rejects_iteration_over_objects_without_iter() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Indexed:
            def __getitem__(self, index: int) -> int:
                return index


        class Listy:
            def __iter__(self) -> list[int]:
                return [1, 2]


        class Plain:
            pass


        def main() -> None:
            for item in Indexed():
                print(item)
            a, b = Indexed()
            print(a, b)
            print(3 in Plain())
            for value in Listy():
                print(value)


        main()
    "}), @"
    input.py:7:27: error[unsupported-syntax] `__iter__` that returns a type other than an iterator is not supported
    input.py:16:17: error[unsupported-syntax] iterating over an object is not supported
    input.py:18:12: error[unsupported-syntax] unpacking an object is not supported
    input.py:20:11: error[unsupported-operator] Operator `in` is not supported between objects of type `Literal[3]` and `Plain`
    input.py:20:11: error[unsupported-syntax] `in` on an object of `Plain`, which has no `__contains__` or `__iter__` is not supported
    input.py:21:18: error[not-iterable] Object of type `Listy` is not iterable
    ");
}

#[test]
fn rejects_calls_of_objects_that_need_a_function() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Callable


        class Fact:
            def __call__(self, n: int) -> int:
                return n


        class Deco:
            @staticmethod
            def __call__(n: int) -> int:
                return n


        def apply(f: Callable[[int], int]) -> int:
            return f(1)


        def make() -> Callable[[int], int]:
            return Fact()


        f = Fact()
        print(f.__call__(1))
        print(callable(f))
        print(sorted([1, 2], key=Fact()))
        print(apply(Fact()))
        g: Callable[[int], int] = Fact()
        print(g(1), make()(2), Deco()(3))
    "}), @"
    input.py:11:9: error[unsupported-syntax] decorator on `__call__` is not supported
    input.py:20:12: error[unsupported-operation] an object where a `Callable` is expected is not supported
    input.py:24:7: error[unsupported-syntax] attribute `__call__` is not supported yet
    input.py:25:7: error[unsupported-operation] builtin `callable` is not supported yet
    input.py:26:26: error[unsupported-operation] an object where a `Callable` or a `key` function is expected is not supported
    input.py:27:13: error[unsupported-operation] an object where a `Callable` or a `key` function is expected is not supported
    input.py:28:27: error[unsupported-syntax] an object where a `Callable` is expected is not supported
    ");
}
