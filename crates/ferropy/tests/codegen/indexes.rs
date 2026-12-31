use indoc::indoc;

use crate::differential;

#[test]
fn objects_as_indexes_call_their_index_method() {
    differential::compare(include_str!("../fixtures/indexes.py"));
}

#[test]
fn a_union_of_an_integer_and_an_object_converts_either_as_an_index() {
    differential::compare(include_str!("../fixtures/union_indexes.py"));
}

#[test]
fn unions_of_containers_and_objects_have_items() {
    differential::compare(include_str!("../fixtures/union_items.py"));
}

#[test]
fn unions_of_containers_have_items_of_unrelated_classes() {
    differential::compare(include_str!("../fixtures/items_of_unrelated_classes.py"));
}

#[test]
fn an_item_of_an_object_or_a_list_is_iterable() {
    differential::compare(include_str!("../fixtures/iterated_union_items.py"));
}

#[test]
fn objects_can_return_a_bool_for_an_int_item() {
    differential::compare(include_str!("../fixtures/bool_items.py"));
}

#[test]
fn rejects_items_that_a_union_does_not_support() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Bag:
            def __getitem__(self, key: str) -> int:
                return 1


        def narrowed(x: list[int | str] | dict[int, int | str]) -> str:
            return x[0] if isinstance(x[0], str) else ''


        def sliced(x: str | list[int], y: list[int] | Bag) -> None:
            print(x[0:1], y[0:1])  # type: ignore


        def mistyped(x: list[int] | Bag, key: int) -> None:
            print(x[key])  # type: ignore


        def optional(x: list[int] | None) -> None:
            x[0] = 1  # type: ignore


        print(narrowed([1]), sliced('', [1]), mistyped([1], 0), optional([1]))
    "}), @"
    input.py:7:12: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:11:11: error[unsupported-union] `x` has union type str | list[int] where it needs one type
    input.py:11:19: error[unsupported-syntax] suppressing the type error `invalid-argument-type` is not supported
    input.py:11:19: error[unsupported-syntax] slicing an object is not supported
    input.py:15:11: error[unsupported-syntax] suppressing the type error `invalid-argument-type` is not supported
    input.py:15:11: error[unsupported-syntax] `[]` that can call `Bag.__getitem__` with a type that it does not accept is not supported
    input.py:19:5: error[unsupported-union] `x` has union type list[int] | None where it needs one type
    ");
}

#[test]
fn cleanup_reads_an_item_that_the_try_statement_stores_in_a_union() {
    differential::compare(indoc! {"
        def f(x: list[int] | dict[int, int], n: int) -> None:
            try:
                x[0] = n
            finally:
                print(x[0])


        f([1], 2)
        f({}, 3)
    "});
}

#[test]
fn rejects_stale_tests_of_the_items_of_a_union() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def change(x: list[int] | dict[int, int]) -> None:
            x[0] = 1


        def clear(x: list[bool] | dict[int, bool]) -> None:
            x[0] = False


        def tested(x: list[bool] | dict[int, bool]) -> int:
            if x[0]:
                clear(x)
                if x[0]:
                    return 1
                return 2
            return 3


        def joined(flag: bool) -> int:
            x: list[int] | dict[int, int]
            if flag:
                x = [5]
                x[0] = 0
            else:
                x = {}
                x[0] = 0
            change(x)
            if x[0] == 0:
                return 1
            return 2


        print(tested([True]), joined(True))
    "}), @"
    input.py:12:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:27:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    ");
}

#[test]
fn objects_can_return_another_item_after_a_test() {
    differential::compare(include_str!("../fixtures/changing_items.py"));
}

#[test]
fn rejects_stale_items_of_an_object_where_code_needs_their_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Generic, TypeVar

        T = TypeVar('T')


        class Flip(Generic[T]):
            def __init__(self) -> None:
                self.on = False

            def __getitem__(self, key: int) -> int | str:
                self.on = not self.on
                return 1 if self.on else 'changed'


        def run(x: Flip[int]) -> None:
            if isinstance(x[0], int):
                print(x[0] * 2)


        run(Flip())
    "}), @"input.py:17:15: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported");
}

#[test]
fn rejects_stale_items_whose_own_items_have_another_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def rows(x: list[list[int] | list[str]]) -> None:
            x[0] = [1]
            x.reverse()
            print(x[0][0] * 2)


        def optional(x: list[int | str | None]) -> None:
            if x[0] is not None:
                x.reverse()
                y = x[0]
                print(y if isinstance(y, int) else y.upper())


        rows([[1], ['a']])
        optional([1, None])
    "}), @"
    input.py:4:11: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:10:13: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    ");
}

#[test]
fn rejects_stale_items_whose_type_a_type_variable_gives() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Generic, TypeVar

        T = TypeVar('T')


        class Alt(Generic[T]):
            def __init__(self, a: T, b: T) -> None:
                self.a = a
                self.b = b

            def __getitem__(self, key: int) -> T:
                self.a, self.b = self.b, self.a
                return self.b


        def run(x: Alt[int | str]) -> None:
            if isinstance(x[0], int):
                print(x[0] * 2)
                print([x[0] + 1 for _ in range(2)])
            match x[1]:
                case int():
                    print(x[1] * 2)
            if isinstance(x[+1], int):
                print(x[True] * 2)


        def bound(y: Alt[int | str] | list[int | str]) -> None:
            if isinstance((x := y)[0], int):
                print(x[0] * 2)


        def rows(x: list[Alt[int | str]]) -> None:
            if isinstance(x[+0][False], int):
                print(x[0][0] * 2)


        run(Alt(1, 'b'))
        bound(Alt(1, 'b'))
        rows([Alt(1, 'b')])
    "}), @"
    input.py:18:15: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:19:16: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:22:19: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:24:15: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:29:15: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:34:15: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    ");
}

#[test]
fn rejects_stale_tests_of_the_items_of_an_object() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Flip:
            def __init__(self) -> None:
                self.on = False

            def __getitem__(self, key: int) -> bool:
                self.on = not self.on
                return self.on


        def run(x: Flip) -> int:
            if x[0]:
                if x[0]:
                    return 1
                return 2
            return 3


        print(run(Flip()))
    "}), @"input.py:12:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported");
}

#[test]
fn objects_as_indexes_raise_what_their_index_method_raises() {
    differential::compare_error(include_str!("../fixtures/indexes_raises.py"));
}

#[test]
fn objects_repeat_a_sequence_after_their_methods_give_up() {
    differential::compare(include_str!("../fixtures/repetition.py"));
}

#[test]
fn builtins_convert_objects_with_their_index_method() {
    differential::compare(include_str!("../fixtures/index_arguments.py"));
}

// No direct use of `__index__` makes the emitter write the inherited method.
#[test]
fn an_inherited_index_method_needs_no_direct_use() {
    differential::compare(indoc! {"
        class Base:
            def __index__(self) -> int:
                return 65


        class Child(Base):
            pass


        items: list[Base] = [Base(), Child()]
        print(bytes(items))
    "});
}
