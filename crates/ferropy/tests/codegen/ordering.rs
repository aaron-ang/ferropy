use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn min_and_max() {
    assert_translation!(indoc! {"
        def extremes(xs: list[int], words: tuple[str, ...]) -> None:
            print(min(xs), max(xs), min(words), max(words))
            print(min(xs, default=-1), max(words, default='none'))


        empty: list[int] = []
        extremes([3, 1, 2], ('pear', 'fig'))
        print(min(empty, default=-1), max((), default=7))
        print(min(3, True, 1), max(True, 1), max(1, True), min(1, True))
        print(min('b', 'a', 'c'), max(['', 'é', 'z']), min(['ab', 'a', 'b']))
        print(max([False, 0]), min([1, True]), max(1000000000000000000000000000000, 3))
    "});
}

#[test]
fn min_and_max_defaults_of_other_types() {
    assert_translation!(indoc! {"
        def pick(xs: list[int], words: tuple[str, ...]) -> None:
            print(max(xs, default=None), min(words, default=0))


        empty: list[int] = []
        pick([2, 5], ('b', 'a'))
        pick(empty, ())
        print(min(empty, default=None) is None)
    "});
}

#[test]
fn sorted_and_sort() {
    assert_translation!(indoc! {"
        def order(xs: list[int], words: tuple[str, ...], backwards: bool) -> None:
            print(sorted(xs), sorted(words), sorted(xs, reverse=backwards))
            alias = xs
            print(xs.sort(reverse=not backwards), alias)
            xs.sort()
            print(alias, sorted(()), sorted([True, 1, 0, False]))
            print(sorted([1, True, 0, False], reverse=True))
            mixed = [True, 1]
            mixed.sort(reverse=True)
            print(mixed, sorted(['b', 'B', 'é', 'a', '']))


        order([3, 1, 2, 1000000000000000000000, -4], ('pear', 'fig', 'apple'), True)
    "});
}

// The empty message changed in Python 3.12, so compare it on every release.
#[test]
fn min_and_max_of_nothing_raise() {
    differential::compare_messages("xs: list[int] = []\nprint(min(xs))\n");
    differential::compare_messages(indoc! {"
        def top(xs: tuple[str, ...]) -> str:
            return max(xs)


        print(top(()))
    "});
}

#[test]
fn min_and_max_evaluate_arguments_in_order() {
    assert_translation!(indoc! {"
        def seen(value: int) -> int:
            print('seen', value)
            return value


        print(min([2, 1], default=seen(0)))
        print(max(seen(1), seen(3), seen(2)))
    "});
}

#[test]
fn rejects_unordered_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        floats = [1.5, 2.0]
        mixed: list[int | str] = [1, 'a']
        pairs = [(1, 'a'), (2, 'b')]


        def loose(a: tuple, b: tuple[int, ...], c: tuple[int, str]) -> None:
            print(max(a, a))
            print(min([b]))
            print(sorted(c))


        print(min(floats))
        print(max(mixed))
        print(min(pairs))
        print(max(1, 2.5))
        print(min('abc'))
        print(sorted(floats))
        floats.sort()
        print(sorted('cba'))
        print(sorted(pairs, reverse=True))
    "}), @r#"
    input.py:7:11: error[unsupported-operation] ordering `tuple[Unknown, ...]` values with `max` is not supported yet
    input.py:8:11: error[unsupported-operation] ordering `tuple[int, ...]` values with `min` is not supported yet
    input.py:9:11: error[unsupported-operation] ordering `int | str` values with `sorted` is not supported
    input.py:12:7: error[unsupported-operation] ordering `float` values with `min` is not supported
    input.py:13:7: error[unsupported-operation] ordering `int | str` values with `max` is not supported
    input.py:14:7: error[unsupported-operation] ordering `tuple[int, str]` values with `min` is not supported yet
    input.py:15:7: error[unsupported-operation] ordering `Literal[1] | float*` values with `max` is not supported
    input.py:16:11: error[unsupported-operation] `min` over `Literal["abc"]` is not supported yet
    input.py:17:7: error[unsupported-operation] ordering `float` values with `sorted` is not supported
    input.py:18:1: error[unsupported-operation] ordering `float` values with `list.sort` is not supported
    input.py:19:14: error[unsupported-operation] `sorted` over `Literal["cba"]` is not supported yet
    input.py:20:7: error[unsupported-operation] ordering `tuple[int, str]` values with `sorted` is not supported yet
    "#);
}
