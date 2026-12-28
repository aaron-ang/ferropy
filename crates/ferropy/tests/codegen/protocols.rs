use indoc::indoc;

use crate::differential;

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
