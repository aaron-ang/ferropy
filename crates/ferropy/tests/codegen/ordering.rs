use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn min_and_max() {
    differential::compare(indoc! {"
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
    differential::compare(indoc! {"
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
    differential::compare(indoc! {"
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
    differential::compare(indoc! {"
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

// Sets hold no equal elements, and the keys here are distinct, so the
// results do not depend on the order of the sets.
#[test]
fn ordering_strings_and_sets() {
    differential::compare(indoc! {"
        def extremes(word: str, numbers: set[int], frozen: frozenset[str]) -> None:
            print(min(word), max(word), sorted(word), sorted(word, reverse=True))
            print(min(numbers), max(numbers), sorted(numbers, reverse=True))
            print(min(frozen), max(frozen), sorted(frozen))
            print(min(word, key=lambda c: c == 'a'), max(numbers, key=lambda n: -n))
            print(sorted(frozen, key=len, reverse=True))


        extremes('héllo', {3, 1, 2}, frozenset(['pear', 'fig', 'apple']))
        empty: set[int] = set()
        print(min('', default='none'), max(empty, default=-1), sorted(''), sorted(empty))
        print(max(frozenset([4, 5]), key=lambda v: v % 5, default=0))
    "});
    differential::compare_messages("print(min(''))\n");
    differential::compare_messages("empty: frozenset[int] = frozenset()\nprint(max(empty))\n");
}

// `sorted` copies the set before it runs the key, while `max` iterates it
// live, so only `max` sees the set grow and fails.
#[test]
fn keys_that_grow_a_set_raise() {
    differential::compare_messages(indoc! {"
        def grow(values: set[int], value: int) -> int:
            values.add(value + 10)
            return value


        values = {1, 2}
        print(sorted(values, key=lambda v: grow(values, v)))
        print(max(values, key=lambda v: grow(values, v)))
    "});
}

#[test]
fn ordering_floats_and_lists() {
    differential::compare(indoc! {"
        def extremes(xs: list[float], rows: list[list[float]]) -> None:
            print(min(xs), max(xs), sorted(xs), sorted(xs, reverse=True))
            print(min(rows), max(rows), sorted(rows), sorted(rows, reverse=True))
            print(min(xs, default=0), max(rows, default=None), min(2, 1.5, True))
            print(sorted(xs, key=lambda x: -x), max(rows, key=lambda row: row[1:]))
            print(min(xs, key=abs), sorted(rows, key=lambda row: (len(row), row)))
            xs.sort()
            rows.sort(reverse=True)
            print(xs, rows)


        extremes([2.5, -1, 0.5, 3, 1e300], [[1, 2.5], [1], [], [0.5, 2], [1, 2]])
        print(sorted([1.0, 1, True, 0.5]), sorted([1.0, True, 1, 2], reverse=True))
        print(min([[1, 'b'], [0], [1, 'a']]), sorted(['b', 'a'], key=lambda w: [w, 1.5]))
        print(max({1.5: 'a', -2.0: 'b'}), sorted({'a': [2.5], 'b': [1]}.values()))
    "});
}

#[test]
fn ordering_values_of_two_kinds_raises() {
    let mixed = "mixed: list[int | str] = [1, 'a', 2]\n";
    differential::compare_messages(&format!("{mixed}print(min(mixed))\n"));
    differential::compare_messages(&format!("{mixed}print(max(mixed, default=0))\n"));
    differential::compare_messages(&format!("{mixed}print(min(mixed, key=lambda m: [m]))\n"));
    differential::compare_messages("print(max([[1, 2], [1, 'a']]))\n");
    // The pair that a sort compares first is unspecified, and with it the
    // order of the types in the message.
    differential::compare_error(&format!("{mixed}print(sorted(mixed))\n"), "TypeError");
    differential::compare_error(&format!("{mixed}mixed.sort(reverse=True)\n"), "TypeError");
    differential::compare_error(
        &format!("{mixed}print(sorted(mixed, key=lambda m: [0, m]))\n"),
        "TypeError",
    );
    differential::compare_error(
        &format!("{mixed}mixed.sort(key=lambda m: (m, 0))\n"),
        "TypeError",
    );
}

// Values around a NaN sort in an unspecified order, so print only how many
// there are.
#[test]
fn sorting_nan_keeps_every_value() {
    differential::compare(indoc! {"
        nan = 1e308 * 10 - 1e308 * 10
        values = [i * 37 % 101 + 0.5 for i in range(200)]
        for i in range(0, 200, 9):
            values[i] = nan
        rows = [[v, -v] for v in values]
        print(len(sorted(values)), len(sorted(values, reverse=True)), len(sorted(rows)))
        print(len(sorted(values, key=lambda v: [v])), len(sorted(rows, key=lambda r: r[1])))
        values.sort()
        rows.sort(reverse=True)
        print(len(values), len(rows))
        groups = {nan: {1}, 1e308 * 10 - 1e308 * 10: {2}}
        print(len(sorted(groups.items())), len(sorted(groups.items(), reverse=True)))
        pairs = {(nan, 0): {1}, (1e308 * 10 - 1e308 * 10, 0): {2}}
        print(len(sorted(pairs.items())), len(sorted(pairs.items(), reverse=True)))
    "});
}

// Containers that hold the same NaN object compare their next elements, as
// CPython matches the same object before trying `==`.
#[test]
fn sorting_compares_past_the_same_nan() {
    differential::compare(indoc! {"
        nan = 1e308 * 10 - 1e308 * 10
        rows = [[nan, 2], [nan, 1], [nan, 3]]
        print(sorted(rows), sorted(rows, reverse=True), min(rows), max(rows))
        rows.sort()
        print(rows)
    "});
}

#[test]
fn ordering_tuples() {
    differential::compare(indoc! {"
        def extremes(pairs: list[tuple[int, str]], rows: tuple[tuple[float, ...], ...]) -> None:
            print(min(pairs), max(pairs), sorted(pairs), sorted(pairs, reverse=True))
            print(min(rows), max(rows, default=()), sorted(rows))
            print(sorted(pairs, key=lambda p: (p[1], -p[0])), max(rows, key=lambda r: r[1:]))
            pairs.sort(key=lambda p: (len(p[1]), p))
            print(pairs)


        extremes([(2, 'b'), (1, 'z'), (2, 'a'), (1, 'zz')], ((1.5, 2), (1.5,), (), (0.5, 9)))
        mixed = [(1, 'a', 2.5), (1, 'a'), (0, 'b')]
        print(sorted(mixed), min(mixed), max({(1, 'a'): 2, (0, 'b'): 1}.items()))
        words = ['bb', 'a', 'cc']
        print(sorted(words, key=lambda w: (len(w), w)), min(words, key=lambda w: (-len(w), w)))
    "});
    let mixed = "mixed: list[tuple[int | str, int]] = [(1, 0), ('a', 0), (2, 1)]\n";
    differential::compare_messages(&format!("{mixed}print(min(mixed))\n"));
    differential::compare_error(&format!("{mixed}print(sorted(mixed))\n"), "TypeError");
}

#[test]
fn ordering_evaluates_arguments_before_iterating() {
    differential::compare(indoc! {"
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
    differential::compare(indoc! {"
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
    differential::compare([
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

#[test]
fn ordering_by_keys() {
    differential::compare(indoc! {"
        SCALE = 10
        v = 'global'
        pairs = [(1, 'b'), (0, 'a'), (1, 'a')]
        floats = [2.5, -1.0, 0.5]


        def rank(xs: list[int], words: tuple[str, ...], offset: int) -> None:
            v = -1
            print(sorted(xs, key=lambda v: -v), sorted(words, key=lambda w: (len(w), w)))
            print(min(xs, key=lambda x: (x - offset) * (x - offset)), max(words, key=lambda w: len(w)))
            print(max(xs, key=lambda x: x % 3), min(words, key=lambda w: w[-1], default='none'))
            print(max(3, -7, 5, key=lambda x: x * x * v), v)
            xs.sort(key=lambda x: x % 2 == 0, reverse=True)
            print(xs)


        rank([4, -3, 1, 6, 9], ('pear', 'Fig', 'apple', 'kiwi'), 2)
        print(sorted(pairs, key=lambda p: p[0]), sorted(pairs, key=lambda p: (p[0], p[1])))
        print(sorted(floats, key=lambda f: f > 0), min(floats, key=lambda f: 1, default=None))
        print(sorted(range(6), key=lambda v: v % SCALE % 3, reverse=True), v)
        print(sorted({'b': 1, 'a': 2}.items(), key=lambda kv: kv[1]))
        print(sorted([1, 2], key=None), max([1, 2], key=None))
        ys = [3, 1, 2]
        ys.sort(key=None)
        print(ys, min(5, 2, 8, key=lambda x: -x), max(ys, key=lambda x: x % 2, default=0))
        empty: list[int] = []
        print(min(empty, key=lambda x: x, default='none'), max(empty, key=lambda x: x, default=None))
        print(sorted(ys, key=lambda v, /: -v))
        print(min(ys, key=lambda x: min(ys, key=lambda y: (x - y - 2) * (x - y - 2)) - x))
        print(max(ys, key=lambda x: max(ys, key=lambda x: -x) - x))
    "});
}

#[test]
fn keys_shadow_comprehension_variables() {
    differential::compare(indoc! {"
        xs = [[3, 1, 2], [5, 4]]
        print([sorted(x, key=lambda x: -x) for x in xs])
        print([min(x, key=lambda x: x % 3) for x in xs])
        print(min([1, 2], key=lambda x: len([x for x in [x, 5] if x > 1])))
        print(sorted([4, 1], key=lambda v: [v for v in [v, 0]][0]))
    "});
}

#[test]
fn ordering_by_function_keys() {
    differential::compare(indoc! {"
        from collections.abc import Callable


        def neg(v: int) -> int:
            return -v


        def ident(x: int) -> int:
            return x


        def initial(w: str) -> str:
            return w[0]


        def by(g: Callable[[str], int], words: list[str]) -> list[str]:
            return sorted(words, key=g)


        words = ['ccc', 'a', 'bb', 'cb']
        print(sorted([3, 1, 2], key=neg), max([3, 1, 2], key=neg), min(3, 1, 2, key=neg))
        print(sorted([True, 0, 2], key=ident), sorted(words, key=initial))
        words.sort(key=initial, reverse=True)
        print(words, by(lambda w: len(w), words))
    "});
}

#[test]
fn ordering_by_builtin_keys() {
    differential::compare(indoc! {"
        words: list[str] = ['ccc', 'a', 'bb', 'cb']
        nested = [[1, 2], [], [3]]
        print(sorted(words, key=len), max(words, key=len), min('ab', 'c', key=len))
        print(sorted([3, -1, 2, -5], key=abs), min(range(-3, 2), key=abs), max([True, -2], key=abs))
        print(sorted([10, 9, 100], key=str), max(nested, key=len), min(nested, key=len, default=None))
        words.sort(key=len, reverse=True)
        print(words, sorted(['a', 1, 'b'], key=str), sorted({'bb': 1, 'a': 2}, key=len))
        print(sorted([[1], 'ab', (1, 2, 3), {}], key=len))
        lengths = {'a': [1, 2, 3], 'b': []}
        print(sorted(lengths.items(), key=len), max({1: 'a', 2: 'b'}.items(), key=repr))
    "});
}

#[test]
fn keys_see_the_values_as_they_iterate() {
    differential::compare(indoc! {"
        def shrink(xs: list[int], value: int) -> int:
            print('key', value, xs)
            xs.pop()
            return value


        def grow(xs: list[int], value: int) -> int:
            xs.append(value)
            return -value


        def grow_dict(d: dict[int, int], key: int) -> int:
            d[key + 10] = key
            return -key


        def either(values: list[int] | tuple[str, ...], xs: list[int]) -> None:
            print(max(values, key=lambda v: shrink(xs, 0)))
            print(max(values, key=lambda v: v if isinstance(v, int) else len(v)))


        xs = [5, 4, 3, 2, 1]
        print(min(xs, key=lambda v: shrink(xs, v)), xs)
        ys = [1, 2, 3, 4]
        either(ys, ys)
        either(('a', 'bcd', 'ef'), [0, 0, 0])
        print(sorted(ys, key=lambda v: grow(ys, v)), ys)
        d = {1: 2, 3: 4}
        print(sorted(d.items(), key=lambda kv: grow_dict(d, kv[0])), d)
    "});
}

#[test]
fn keys_run_once_in_order() {
    differential::compare(indoc! {"
        def trace(tag: str, value: int) -> int:
            print(tag, value)
            return -value


        def peek(xs: list[int], value: int) -> int:
            print('during sort', xs, len(xs))
            return value


        xs = [2, 3, 1]
        print(sorted(xs, key=lambda v: trace('sorted', v)))
        print(min(xs, key=lambda v: trace('min', v)), max(xs, key=lambda v: trace('max', v)))
        xs.sort(key=lambda v: peek(xs, v))
        print(xs)
    "});
}

#[test]
fn failing_keys_raise() {
    differential::compare_messages("print(sorted([1, 0], key=lambda v: 1 // v))\n");
    differential::compare_messages("xs = [1, 0]\nxs.sort(key=lambda v: 1 // v)\nprint(xs)\n");
    differential::compare_messages(indoc! {"
        def grow(xs: list[int], value: int) -> int:
            xs.append(value)
            return value


        xs = [2, 1]
        xs.sort(key=lambda v: grow(xs, v))
    "});
    differential::compare_messages(indoc! {"
        def grow(xs: list[int], value: int) -> int:
            xs.append(value)
            return 1 // value


        xs = [1, 0]
        xs.sort(key=lambda v: grow(xs, v))
    "});
    differential::compare_messages("xs: list[int] = []\nprint(min(xs, key=lambda v: v))\n");
    let grow_dict = indoc! {"
        def grow(d: dict[int, int], key: int) -> int:
            d[key + 10] = key
            return key


        d = {1: 2, 3: 4}
    "};
    differential::compare_messages(&format!(
        "{grow_dict}print(min(d, key=lambda k: grow(d, k)))\n"
    ));
    differential::compare_messages(&format!(
        "{grow_dict}print(max(d.items(), key=lambda kv: grow(d, kv[0])))\n"
    ));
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
        nested = [[1], [2]]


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
        print(sorted(floats, key=lambda f: f))
        print(min(pairs, key=lambda p: p))
        print(max(floats, key=abs))
        print(min(nested, key=list.pop))
        print(sorted(pairs, key=lambda p, q=1: p[0]))
        print(min(floats, key=lambda f: (f, 1)))
        print(sorted(mixed, key=lambda m: m))
        print(sorted(pairs, key=lambda *p: 0))
        print(sorted(pairs, key=lambda *, p: 0))
        f = lambda v: v
        sized = ['a', 'bc']
        print(max(sized, key=len))
        sized.sort(key=len)
    "}), @"
    input.py:8:11: error[unsupported-operation] ordering `tuple[Unknown, ...]` values with `max` is not supported
    input.py:29:7: error[unsupported-operation] ordering by the keys that `list.pop` returns with `min` is not supported
    input.py:30:35: error[dynamic-type] `q` has type Unknown | Literal[1]
    input.py:33:32: error[dynamic-type] `*p` has type tuple[Unknown, ...]
    input.py:34:7: error[no-matching-overload] No overload of function `sorted` matches arguments
    input.py:34:35: error[dynamic-type] `p` has type Unknown
    input.py:35:5: error[unsupported-syntax] lambda is not supported yet
    input.py:37:7: error[unsupported-type] `max(sized, key=len)` has type Sized
    ");
}

#[test]
fn rejects_values_the_runtime_does_not_order() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Any, TypeAlias


        def order(
            numbers: list[complex],
            maybe: list[int | None],
            groups: list[set[int]],
            rows: list[list[complex]],
            tables: list[dict[str, int]],
        ) -> None:
            print(min(numbers), max(maybe), sorted(groups), sorted(rows))
            tables.sort()
            print(sorted(maybe, key=lambda m: [m]))


        Tree: TypeAlias = list['Tree | int']


        def deep(trees: list[Tree], loose: list[list[Any]]) -> None:
            print(sorted(trees), min(loose))
    "}), @"
    input.py:11:11: error[dynamic-type] `min(numbers)` has type Unknown
    input.py:11:15: error[invalid-argument-type] Argument to function `min` is incorrect: Argument type `complex` does not satisfy upper bound `SupportsDunderLT[Any] | SupportsDunderGT[Any]` of type variable `SupportsRichComparisonT`
    input.py:11:25: error[dynamic-type] `max(maybe)` has type Unknown
    input.py:11:29: error[invalid-argument-type] Argument to function `max` is incorrect: Argument type `int | None` does not satisfy upper bound `SupportsDunderLT[Any] | SupportsDunderGT[Any]` of type variable `SupportsRichComparisonT`
    input.py:11:37: error[unsupported-operation] ordering `set[int]` values with `sorted` is not supported
    input.py:11:53: error[unsupported-operation] ordering `list[complex]` values with `sorted` is not supported
    input.py:12:5: error[invalid-argument-type] Argument to bound method `list.sort` is incorrect: Argument type `dict[str, int]` does not satisfy upper bound `SupportsDunderLT[Any] | SupportsDunderGT[Any]` of type variable `SupportsRichComparisonT`
    input.py:13:11: error[unsupported-operation] ordering by `list[int | None]` keys with `sorted` is not supported
    input.py:16:7: error[unsupported-type] `TypeAlias` has type <special-form 'typing.TypeAlias'>
    input.py:16:19: error[unsupported-type] `list` has type <class 'list'>
    input.py:16:19: error[unsupported-type] `list['Tree | int']` has type <class 'list[Tree | int]'>
    input.py:20:11: error[unsupported-operation] ordering `Tree` values with `sorted` is not supported
    input.py:20:26: error[unsupported-operation] ordering `list[Any]` values with `min` is not supported
    ");
}

#[test]
fn rejects_tuples_holding_values_the_runtime_does_not_order() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Any


        def order(
            numbers: list[tuple[int, complex]],
            maybe: list[tuple[str, int | None]],
            loose: list[tuple[int, Any]],
            nested: list[tuple[int, list[set[int]]]],
            words: list[str],
        ) -> None:
            print(min(numbers), max(maybe), sorted(loose), sorted(nested))
            print(sorted(words, key=lambda w: (w, None)))
    "}), @"
    input.py:11:11: error[unsupported-operation] ordering `tuple[int, complex]` values with `min` is not supported
    input.py:11:25: error[unsupported-operation] ordering `tuple[str, int | None]` values with `max` is not supported
    input.py:11:37: error[unsupported-operation] ordering `tuple[int, Any]` values with `sorted` is not supported
    input.py:11:52: error[unsupported-operation] ordering `tuple[int, list[set[int]]]` values with `sorted` is not supported
    input.py:12:11: error[unsupported-operation] ordering by `None` keys with `sorted` is not supported
    ");
}

#[test]
fn ordering_generators() {
    differential::compare_messages(indoc! {"
        def show(label: str, value: int) -> int:
            print(label, value)
            return value


        def items(label: str) -> list[int]:
            print(label)
            return [3, 1, 2]


        words = ['pear', 'fig', 'apple']
        empty: list[int] = []
        print(min(len(w) for w in words), max(w for w in words if 'p' in w))
        print(sorted(x * y for x in range(3) for y in items('inner')))
        print(sorted((w for w in words), reverse=True), max((x for x in empty), default=-1))
        print(min((show('item', x) for x in items('outer')), key=lambda v: show('key', -v)))
        print(max((show('item', x) for x in items('outer')), default=show('default', 0)))
        print(sorted((show('item', x) for x in items('outer')), key=lambda v: show('key', v)))
        print(min((w for w in words), key=len, default=''), sorted(c for c in 'bca'))


        def flag(label: str) -> bool:
            print(label)
            return True


        def shifted(xs: list[int], n: int) -> int:
            return max((x + n for x in xs), key=lambda v: v - n, default=n)


        print(max((show('item', x) for x in items('outer')), key=lambda v: show('key', -v), default=show('default', 0)))
        print(sorted((show('item', x) for x in items('outer')), reverse=flag('reverse')))
        print(shifted([1, 5, 2], 10), shifted([], 3))
    "});
}

#[test]
fn ordering_failing_generators() {
    differential::compare_messages("print(min(x for x in range(0)))\n");
    differential::compare_messages(
        "print(max((x for x in [1, 2]), default=9, key=lambda v: 1 // (v - 2)))\n",
    );
    differential::compare_messages("print(sorted(10 // x for x in [5, 0]))\n");
}

#[test]
fn ordering_generators_of_other_kinds() {
    differential::compare(indoc! {"
        floats = [1.5, 2.0, -0.5]
        words = ['pear', 'fig']
        pairs = [(2, 'b'), (1, 'z'), (2, 'a')]
        print(min(f for f in floats), sorted((f for f in floats), key=lambda f: -f))
        print(max(w + '!' for w in words), sorted(p for p in pairs))
        print(sorted(x / 2 for x in range(3)), max([x] for x in range(3)))
    "});
    differential::compare_messages(indoc! {"
        mixed: list[int | str] = [1, 'a']
        print(max(m for m in mixed))
    "});
}

#[test]
fn ordering_generators_that_call_lambdas() {
    differential::compare(indoc! {"
        def biggest() -> int:
            r = max(sorted([3, x], key=lambda v: -v)[0] for x in range(2))
            return r
        s = set(sorted([3, x], key=lambda v: -v)[0] for x in range(2))
        print(biggest(), s)
    "});
}

#[test]
fn rejects_unordered_generators() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        sets = [{1}, {2}]
        print(min(s for s in sets))
        keys: list[int | None] = [1, None]
        print(sorted((k for k in keys), key=lambda k: [k]))
    "}), @"
    input.py:2:7: error[unsupported-operation] ordering `set[int]` values with `min` is not supported
    input.py:4:7: error[unsupported-operation] ordering by `list[int | None]` keys with `sorted` is not supported
    ");
}
