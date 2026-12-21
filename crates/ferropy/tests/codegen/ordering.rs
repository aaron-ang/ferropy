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

#[test]
fn ordering_ranges_and_dicts() {
    assert_translation!(indoc! {"
        def views(ages: dict[str, int], n: int) -> None:
            print(min(ages), max(ages.keys()), sorted(ages.values(), reverse=True))
            print(max(range(n)), min(range(n, 0, -2)), sorted(range(3, n)))
            print(max(range(0), default=None), min(ages.values(), default=0))
            print(min(ages.items()), sorted(ages.items(), reverse=True))
            print(sorted(range(n), reverse=True), sorted({'a': True, 'b': 1, 'c': 0}.values()))
            big = 1000000000000000000000
            print(min(range(big, big + 9, 4)), max(range(-big, -big - 9, -3)), sorted(range(big, big - 3, -1)))


        views({'bo': 3, 'al': 7, 'cy': 5}, 9)
        views({'z': 1}, 4)
    "});
}

#[test]
fn ordering_evaluates_arguments_before_iterating() {
    assert_translation!(indoc! {"
        def grow(d: dict[str, int]) -> bool:
            d['z'] = 0
            return True


        def pick(d: dict[str, int]) -> int:
            d['b'] = -2
            return 9


        def append(xs: list[int]) -> bool:
            xs.append(-1)
            return False


        ages = {'a': 1}
        print(sorted(ages, reverse=grow(ages)))
        print(min(ages.values(), default=pick(ages)))
        xs = [3, 2]
        print(sorted(xs, reverse=append(xs)))
    "});
}

#[test]
fn sort_receivers_and_unions() {
    assert_translation!(indoc! {"
        def tidy(grid: list[list[int]], xs: list[int] | list[str]) -> None:
            grid[0].sort(reverse=True)
            xs.sort(reverse=True)
            print(grid, xs, min(xs), sorted(xs, reverse=True))


        def either(values: list[int] | tuple[str, ...]) -> None:
            print(sorted(values), min(values, default=None), max(values))


        tidy([[1, 3, 2], [0]], ['b', 'a'])
        tidy([[]], [2, 1])
        either([3, 1, 2])
        either(('b', 'c', 'a'))
    "});
}

#[test]
fn sorted_reads_another_modules_function() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                import helpers

                print(sorted(helpers.values()), max(helpers.values()))
            "},
        ),
        (
            "helpers.py",
            indoc! {"
                def values() -> list[int]:
                    return [2, 3, 1]
            "},
        ),
    ]);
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
    differential::compare_messages("print(min(range(0)))\n");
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
        print(min({'a': 1.5}.values()))
        print(max({1.5: 'a'}.items()))
        print(sorted(floats, key=None))
        floats.sort(key=None)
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
    input.py:21:7: error[unsupported-operation] ordering `float` values with `min` is not supported
    input.py:22:7: error[unsupported-operation] ordering `float` values with `max` is not supported
    input.py:23:22: error[unsupported-syntax] keyword argument is not supported yet
    input.py:24:13: error[unsupported-syntax] keyword argument is not supported yet
    "#);
}
