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


        def sliced(y: list[int] | Bag) -> None:
            print(y[0:1])  # type: ignore


        def mistyped(x: list[int] | Bag, key: int) -> None:
            print(x[key])  # type: ignore


        def optional(x: list[int] | None) -> None:
            x[0] = 1  # type: ignore


        print(narrowed([1]), sliced([1]), mistyped([1], 0), optional([1]))
    "}), @"
    input.py:7:12: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported
    input.py:11:11: error[unsupported-syntax] suppressing the type error `invalid-argument-type` is not supported
    input.py:11:11: error[unsupported-syntax] `[]` that can call `Bag.__getitem__` with a type that it does not accept is not supported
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

#[test]
fn slice_objects_work_as_first_class_values() {
    differential::compare(indoc! {"
        from __future__ import annotations

        def describe(s: slice[int | None, int | None, int | None]) -> None:
            print(repr(s), s.start, s.stop, s.step, bool(s), isinstance(s, slice), type(s).__name__)
            print(s.indices(10), s.indices(0))


        s1 = slice(5)
        s2 = slice(1, 5)
        s3 = slice(1, 8, 2)
        s4 = slice(None, None, -1)
        describe(s1)
        describe(s2)
        describe(s3)
        describe(s4)

        print(slice(1, 2) == slice(1, 2, None), slice(1, 2) != slice(1, 3))
        print(slice(None, None, -1).indices(10**30))

        xs = [10, 20, 30, 40, 50]
        print(xs[s2], xs[s3], xs[s4])
        print((1, 2, 3, 4, 5)[s2], 'abcdef'[s3], b'abcdef'[s4])
        xs[s2] = [99, 88]
        print(xs)
        del xs[slice(0, 1)]
        print(xs)
        xs[slice(0, 1)] += [77]
        print(xs)

        def pick(seq: list[int], key: int | slice[int | None, int | None, int | None]) -> int | list[int]:
            return seq[key]


        print(pick([1, 2, 3, 4], 1), pick([1, 2, 3, 4], slice(1, 3)))

        def cut_union(x: str | list[str]) -> str | list[str]:
            return x[0:2]


        print(cut_union('abcd'), cut_union(['a', 'b', 'c']))

        cls = slice
        print(repr(cls(2)), repr(cls(1, 4, 2)))
        gen_target = [10, 20, 30, 40]
        gen_target[slice(1, 3)] = (i for i in [99])
        print(gen_target, type(gen_target[s2]).__name__)


        class Plain:
            pass


        print(len(dict.fromkeys(['a'], Plain())))
    "});
}

#[test]
fn slice_errors_match_cpython() {
    differential::compare_error(indoc! {"
        print(type(hash(slice(1))).__name__)
    "});
    differential::compare_error(indoc! {"
        print(slice(1, 5, 0).indices(10))
    "});
    differential::compare_error(indoc! {"
        print(slice(1, 5, 1).indices(-1))
    "});
    differential::compare_error(indoc! {"
        def zero_step(step: int) -> list[int]:
            xs = [1, 2, 3]
            return xs[slice(1, 2, step)]

        print(zero_step(0))
    "});
    differential::compare_error(indoc! {"
        s = slice('a', 2, 1)
        print(s.indices(3))
    "});
}

#[test]
fn user_classes_support_slice_getitem_setitem_and_delitem() {
    differential::compare(indoc! {"
        from __future__ import annotations

        class Buffer:
            def __init__(self, data: list[int]) -> None:
                self.data = data
                self.log: list[str] = []

            def __getitem__(self, key: int | slice[int | None, int | None, int | None]) -> int | list[int]:
                self.log.append(f'get:{key!r}')
                return self.data[key]

            def __setitem__(
                self,
                key: int | slice[int | None, int | None, int | None],
                value: int | list[int],
            ) -> None:
                self.log.append(f'set:{key!r}={value!r}')
                if isinstance(key, slice) and isinstance(value, list):
                    self.data[key] = value
                elif isinstance(key, int) and isinstance(value, int):
                    self.data[key] = value

            def __delitem__(self, key: int | slice[int | None, int | None, int | None]) -> None:
                self.log.append(f'del:{key!r}')
                del self.data[key]


        buf = Buffer([10, 20, 30, 40, 50])
        print(buf[1:4])
        print(buf[::2])
        print(buf[slice(1, 3)])
        buf[1:3] = [99]
        print(buf.data)
        del buf[0:1]
        print(buf.data)
        a, *buf[1:2] = [1, 2, 3]
        print(a, buf.data)
        print(buf.log)


        class Raw:
            def __getitem__(self, key: slice[object, object, object]) -> str:
                return f'{key.start}:{key.stop}:{key.step}'


        raw = Raw()
        print(raw['a':'z':0])
    "});
}
