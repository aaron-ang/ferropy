use indoc::indoc;

use crate::differential;

#[test]
fn iter_takes_ranges_and_dict_views() {
    differential::compare(indoc! {"
        scores = {'a': 1, 'b': 2}
        for value in iter(range(3)):
            print(value)
        for key, value in iter(scores.items()):
            print(key, value)
        for key in iter(scores.keys()):
            print(key)
        print(list(iter(range(2, 9, 3))), list(iter(scores.values())))
        print(next(iter(range(5))), next(iter(scores.items()), None))
    "});
}

#[test]
fn enumerate_counts_from_start() {
    differential::compare(indoc! {"
        names = ['a', 'b', 'c']
        for index, name in enumerate(names):
            print(index, name)
        for index, name in enumerate(names, 5):
            print(index, name)
        for index, name in enumerate(names, start=-1):
            print(index, name)
        print(list(enumerate(range(0))), list(enumerate('xy', 2)))
        print(list(enumerate(x * x for x in range(3))))
    "});
}

#[test]
fn zip_stops_at_the_shortest_iterable() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def numbers() -> Iterator[int]:
            n = 0
            while True:
                print('step', n)
                yield n
                n += 1

        pairs = zip([1, 2, 3], 'ab', numbers())
        print(list(pairs))
        print(list(zip([], [1])), list(zip(range(2), {'k': 1}.values())))
        rest = zip(range(3), range(10))
        print(next(rest), list(rest))
    "});
}

#[test]
fn zip_stored_and_unpacked() {
    differential::compare(indoc! {"
        left = enumerate(['x', 'y'])
        print(next(left))
        print(list(left))
        for a, (b, c) in zip(range(2), enumerate('pq')):
            print(a, b, c)
        print(list(zip(range(3), range(3), range(3), range(3), range(3))))
    "});
}

#[test]
fn zip_strict_reports_length_mismatch() {
    differential::compare(indoc! {"
        try:
            print(list(zip([1, 2], [1], strict=True)))
        except ValueError:
            print('ValueError')
        try:
            print(list(zip([1], [1, 2], strict=True)))
        except ValueError:
            print('ValueError')
        print(list(zip([1, 2], 'ab', strict=True)))
    "});
}

#[test]
fn rejects_a_starred_zip_whose_items_are_dynamic() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        rows = [[1, 2], [3, 4]]
        for a, b in zip(*rows):
            print(a)
    "}), @"
    input.py:2:5: error[dynamic-type] `a` has type Any
    input.py:2:8: error[dynamic-type] `b` has type Any
    ");
}

#[test]
fn zip_without_iterables_and_with_many() {
    differential::compare(indoc! {"
        rows = [[1, 2], [3, 4]]
        print(list(zip()))
        print(list(zip(*rows)))
        print(list(zip(range(2), range(3), range(4), range(5), range(6), range(7))))
        print(list(zip([1, 2], *rows, strict=True)))
    "});
}

#[test]
fn zip_evaluates_arguments_before_calling_iter() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Bag:
            def __init__(self, name: str, items: list[int]) -> None:
                self.name = name
                self.items = items

            def __iter__(self) -> Iterator[int]:
                print('iter', self.name)
                return iter(self.items)


        def make(label: str) -> list[int]:
            print('make', label)
            return [1, 2]


        print(list(zip(make('x'), Bag('c', [7]))))
        print(list(zip(*[make('y')], Bag('d', [5, 6]), strict=True)))
        print(list(zip(Bag('a', [1, 2]), Bag('b', [3]), strict=False)))
        try:
            print(list(zip(Bag('a', [1]), make('z'), strict=True)))
        except ValueError:
            print('ValueError')
    "});
}

#[test]
fn zip_leaves_items_in_the_iterators_it_did_not_finish() {
    differential::compare(indoc! {"
        short_first = iter([1])
        middle = iter([1, 2, 3])
        print(list(zip(iter([0]), middle, iter(['a', 'b']))), list(middle))
        last = iter(['a', 'b', 'c'])
        print(list(zip(range(2), iter([1, 2, 3]), last)), list(last))
        print(list(zip(short_first, range(3))), list(short_first))
    "});
}

#[test]
fn zip_strict_with_three_iterables_names_the_short_one() {
    differential::compare(indoc! {"
        for case in range(3):
            left = iter([1, 2])
            middle = iter([1, 2])
            right = iter([1, 2])
            if case == 0:
                left = iter([1])
            elif case == 1:
                middle = iter([1])
            else:
                right = iter([1])
            try:
                print(list(zip(left, middle, right, strict=True)))
            except ValueError:
                print('ValueError')
            print(list(left), list(middle), list(right))
    "});
}

#[test]
fn zip_stops_an_infinite_generator() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def naturals() -> Iterator[int]:
            n = 0
            while True:
                print('yield', n)
                yield n
                n += 1


        pairs = zip('ab', naturals())
        print(list(pairs))
        print(next(zip(naturals(), naturals())))
    "});
}

#[test]
fn zip_asks_an_iterator_again_after_an_error() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def stumbling() -> Iterator[int]:
            yield 1
            raise ValueError('stumbled')


        def flaky() -> Iterator[int]:
            yield 10
            yield 20


        pairs = zip(stumbling(), flaky())
        try:
            print(list(pairs))
        except ValueError as error:
            print('caught', error)
        print(list(pairs))
    "});
}

#[test]
fn zip_of_an_object_that_raises_then_continues() {
    differential::compare(indoc! {"
        class Shaky:
            def __init__(self) -> None:
                self.calls = 0

            def __iter__(self) -> 'Shaky':
                return self

            def __next__(self) -> int:
                self.calls += 1
                if self.calls == 2:
                    raise ValueError('second call')
                if self.calls > 3:
                    raise StopIteration
                return self.calls


        shaky = Shaky()
        pairs = zip(shaky, 'abcdef')
        for _ in range(4):
            try:
                print(next(pairs))
            except ValueError as error:
                print('raised', error)
            except StopIteration:
                print('stopped')
    "});
}

#[test]
fn enumerate_start_outside_i64_and_bool() {
    differential::compare(indoc! {"
        print(list(enumerate('ab', 2 ** 70)))
        print(list(enumerate('ab', True)))
        print(list(enumerate('ab', start=-(2 ** 63) - 1)))
        print(list(enumerate([], 2 ** 80)))
    "});
}

#[test]
fn enumerate_sees_a_list_that_grows() {
    differential::compare(indoc! {"
        values = [1]
        for index, value in enumerate(values):
            if index < 3:
                values.append(10 + index)
            print(index, value)
        print(values)
    "});
}

#[test]
fn enumerate_reports_a_dict_that_changes_size() {
    differential::compare(indoc! {"
        counts = {'a': 1}
        try:
            for index, key in enumerate(counts):
                counts['b' + str(index)] = index
                print(key)
        except RuntimeError:
            print('RuntimeError')
    "});
}

#[test]
fn enumerate_is_exhausted_once_it_ends() {
    differential::compare(indoc! {"
        stored = enumerate([])
        print(list(stored), list(stored))
        pairs = zip([1], 'x')
        print(list(pairs), next(pairs, None))
    "});
}

#[test]
fn enumerate_and_zip_return_iterators() {
    differential::compare(indoc! {"
        from collections.abc import Iterable, Iterator


        def numbered(words: list[str]) -> Iterator[tuple[int, str]]:
            return enumerate(words, 1)


        def paired(first: Iterable[int], second: Iterator[str]) -> list[tuple[int, str]]:
            return list(zip(first, second))


        print(list(numbered(['a', 'b'])))
        print(paired(range(2), iter(['x', 'y', 'z'])))
        print(paired([5], iter(['q'])))
    "});
}

#[test]
fn enumerate_and_zip_nest() {
    differential::compare(indoc! {"
        for index, (left, right) in enumerate(zip('ab', [1, 2])):
            print(index, left, right)
        print(list(zip(enumerate('ab'), enumerate('cd', 5))))
        print(list(enumerate(zip(range(2), 'xy'), 1)))
    "});
}

#[test]
fn enumerate_and_zip_in_consumers() {
    differential::compare_unordered(indoc! {"
        print(sum(i for i, _ in enumerate('abcd')))
        print(any(a == b for a, b in zip('ab', 'ba')))
        print({k: v for k, v in enumerate('ab', 1)})
        print(set(enumerate('aa')))
    "});
}

#[test]
fn enumerate_and_zip_forward_from_yield_from() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def chain() -> Iterator[tuple[int, str]]:
            yield from enumerate('ab')
            yield from zip([9], 'z')


        print(list(chain()))
    "});
}

#[test]
fn enumerate_and_zip_as_starred_program_arguments() {
    differential::compare(indoc! {"
        def take(first: int, second: str, third: int) -> str:
            return str(first) + second + str(third)


        first = next(zip([1], ['b'], [3]))
        print(take(*first))
    "});
}

#[test]
fn enumerate_reads_variables_rebound_later() {
    differential::compare(indoc! {"
        offset = 10
        pairs = enumerate(value + offset for value in range(2))
        offset = 20
        print(list(pairs))
    "});
}

// A finalizer that advances the zip would have to hold it, and an object
// cannot hold a generator yet, so the gate rejects it with the other
// generators.

#[test]
fn map_applies_builtin_and_program_functions() {
    differential::compare(indoc! {"
        def square(value: int) -> int:
            return value * value


        def scaled(value: int) -> int:
            return value * 3


        words = ['a', 'bb', 'ccc']
        print(list(map(str, [1, 2])))
        print(list(map(bool, [0, 1])))
        print(list(map(len, words)))
        print(list(map(abs, [-1, 2])))
        print(list(map(square, [1, 2, 3])))
        print(list(map(scaled, range(3))))
        print(list(map(list, ['ab', 'c'])))
        print(list(map(tuple, [[1], [2, 3]])))
        print(list(map(set, [[1, 1]])))
        print(list(map(frozenset, [[2, 2]])))
    "});
}

#[test]
fn map_converts_items_with_builtin_functions() {
    differential::compare(indoc! {"
        def double(value: int) -> int:
            return value * 2


        words = ['3', ' 4 ']
        flags: list[int] = [True, 2]
        prices = {'a': 1.5, 'b': 2.5}
        print(list(map(int, words)), list(map(float, words)), list(map(int, '123')))
        print(list(map(str, flags)), list(map(int, flags)), list(map(round, [1.26], [1])))
        print(list(map(int, prices.values())), list(map(len, prices.items())))
        print(list(map(len, prices)), list(map(str.encode, prices.keys())))
        print(list(map(int, (word for word in words))), list(map(float, range(2))))
        print(list(map(int, filter(None, ['1', '']))), list(map(float, reversed(words))))
        print(list(map(int, map(str, [4, 5]))), list(map(float, map(double, [1]))))
        print(list(map(int, map(lambda n: 'x1'[1:] * n, [1, 2]))))
        print(list(map(sum, [[1, 2], [3]])), list(map(any, [[1, 0], [0]])))
        try:
            print(list(map(int, ['1', 'x'])))
        except ValueError:
            print('ValueError')
    "});
}

#[test]
fn map_calls_print_with_an_item_of_each_iterable() {
    differential::compare(indoc! {"
        from typing import Callable


        def each(show: Callable[[int], None], values: list[int]) -> None:
            for value in values:
                show(value)


        for result in map(print, ['a', 'b'], [[1], [2]]):
            print(result)
        each(print, [1, 2])
    "});
}

#[test]
fn map_calls_objects_through_builtin_functions() {
    differential::compare(indoc! {"
        class Box:
            def __init__(self, size: int) -> None:
                self.size = size

            def __len__(self) -> int:
                return self.size

            def __abs__(self) -> int:
                return self.size + 100


        boxes = [Box(0), Box(2)]
        print(list(map(len, boxes)), list(map(abs, boxes)), list(map(bool, boxes)))
        print(list(map(len, map(str, [1, 22]))))
    "});
}

#[test]
fn map_orders_items_with_min_max_and_sorted() {
    differential::compare(indoc! {"
        rows: list[list[int]] = [[4, 2], [3]]
        print(list(map(min, rows)), list(map(max, rows)), list(map(sorted, rows)))
        print(list(map(min, [3, -1], [0, 5])), list(map(max, 'ab', 'ba')))
        rows.append([])
        try:
            print(list(map(max, rows)))
        except ValueError:
            print('ValueError')
        try:
            print(list(map(min, [1, 2], ['a', 'b'])))
        except TypeError:
            print('TypeError')
    "});
}

#[test]
fn max_leaves_the_items_after_one_that_does_not_compare() {
    differential::compare(indoc! {"
        items: list[int | str] = [1, 'x', 2, 3]
        rest = iter(items)
        try:
            print(max(rest))
        except TypeError:
            print('TypeError')
        print(list(rest))
    "});
}

#[test]
fn lazy_iterators_over_an_iterable_continue_after_an_error() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        class Shaky:
            def __init__(self) -> None:
                self.count = 0

            def __iter__(self) -> 'Shaky':
                return self

            def __next__(self) -> int:
                self.count += 1
                if self.count == 2:
                    raise ValueError
                return self.count


        def check(values: Iterable[int]) -> None:
            pairs = enumerate(values)
            print(next(pairs))
            try:
                next(pairs)
            except ValueError:
                print('ValueError')
            print(next(pairs, None))


        check(Shaky())
    "});
}

#[test]
fn iterators_over_a_changed_container_raise_at_each_step() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def twice(items: Iterator[object]) -> None:
            for _ in range(2):
                try:
                    print(next(items))
                except RuntimeError:
                    print('changed')
                except StopIteration:
                    print('ended')


        scores = {1: 1}
        seen = {1}
        backward = reversed(scores.values())
        forward = iter(scores)
        pairs = enumerate(scores.items())
        elements = zip(seen)
        scores[2] = 2
        seen.add(2)
        twice(backward)
        twice(forward)
        twice(pairs)
        twice(elements)
    "});
}

#[test]
fn rejects_map_that_orders_items_without_an_order() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(list(map(max, [[[1j]], [[2j]]])))
    "}), @"input.py:1:16: error[unsupported-operation] ordering `list[complex]` values with `max` is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(list(map(max, zip([1], [2]))))
    "}), @"input.py:1:16: error[unsupported-operation] `max` as a function of values whose types are not known is not supported yet");
}

#[test]
fn orders_the_items_of_lazy_iterators() {
    differential::compare(indoc! {"
        values = [3, 1, 2]
        print(sorted(enumerate(values)), max(zip(values, 'abc')))
        print(sorted(zip(values, 'abc'), reverse=True))
        print(min(map(abs, values)), sorted(map(str, values)), sorted(reversed(values)))
        print(max(enumerate(values), key=lambda pair: pair[1]))
        print(max(filter(None, values), default=0), max(map(abs, values), default=None))
        print(min(map(abs, values[:0]), default=None))
    "});
}

#[test]
fn rejects_ordering_lazy_iterators_whose_items_have_no_order() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(sorted(zip([1j], [2])))
    "}), @"input.py:1:7: error[unsupported-operation] ordering `tuple[complex, int]` values with `sorted` is not supported");
}

#[test]
fn orders_by_keys_that_hold_items() {
    differential::compare(indoc! {"
        rows = [[3, 1], [2, 9], [2]]
        print(sorted(rows, key=max), sorted(rows, key=min), sorted(rows, key=sorted))
        print(sorted(rows, key=tuple), max(rows, key=list), sorted(['ba', 'ab'], key=list))
    "});
}

#[test]
fn enumerate_evaluates_named_arguments_in_order() {
    differential::compare(indoc! {"
        def start(value: int) -> int:
            print('start')
            return value


        def values() -> list[str]:
            print('values')
            return ['a', 'b']


        print(list(enumerate(iterable=values(), start=start(2))))
        print(list(enumerate(start=start(3), iterable=values())))
        print(list(enumerate(iterable=range(2))), list(enumerate(iterable={'a': 1}.items())))
    "});
}

#[test]
fn rejects_map_with_a_starred_function() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Any


        def call(args: list[Any]) -> None:
            map(*args)
    "}), @"input.py:5:9: error[unsupported-syntax] starred argument is not supported yet");
}

#[test]
fn map_applies_lambdas_and_stops_at_the_shortest() {
    differential::compare(indoc! {"
        print(list(map(lambda value: value + 1, [1, 2])))
        print(list(map(lambda a, b: a * b, [1, 2, 3], [4, 5])))
        print(list(map(lambda a, b: a + b, *[[1, 2], [3, 4]])))
    "});
}

#[test]
fn map_and_filter_evaluate_the_function_before_the_iterables() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def pick(label: str) -> bool:
            print('pick', label)
            return True


        def items(label: str) -> list[int]:
            print('items', label)
            return [1, 2]


        print(list(map(lambda value: value + 1, items('a'))))
        print(list(filter(None, items('c'))))
    "});
}

#[test]
fn filter_keeps_true_items_and_truth_of_objects() {
    differential::compare(indoc! {"
        class Flag:
            def __init__(self, on: bool) -> None:
                self.on = on

            def __bool__(self) -> bool:
                print('bool', self.on)
                return self.on


        print(list(filter(None, [0, 1, '', 'x', [], [2]])))
        print(list(filter(bool, [0, 2])))
        print(len(list(filter(None, [Flag(True), Flag(False)]))))
    "});
}

#[test]
fn filter_and_map_stored_and_nested() {
    differential::compare(indoc! {"
        def keep(value: int) -> bool:
            return value % 2 == 0


        evens = filter(keep, range(6))
        print(next(evens), list(evens), next(evens, None))
        print(list(map(str, filter(None, [0, 3]))))
        print(list(zip(map(abs, [-1]), filter(None, 'ab'))))
    "});
}

#[test]
fn map_zips_iterables_and_reads_items_that_raise() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def broken() -> Iterator[int]:
            yield 1
            raise ValueError('broken')


        def add(a: int, b: int) -> int:
            return a + b


        print(list(map(add, [1, 2], [10, 20, 30])))
        try:
            print(list(map(add, broken(), [1, 2])))
        except ValueError as error:
            print('caught', error)
    "});
}

#[test]
fn map_of_a_sorted_and_empty_iterable() {
    differential::compare(indoc! {"
        print(list(map(abs, [])))
        print(list(filter(None, [])))
        print(sum(map(abs, [-2, 3])))
        print(list(map(str, sorted([3, 1]))))
    "});
}

#[test]
fn map_with_starred_iterables_in_any_position() {
    differential::compare(indoc! {"
        rows = [[1, 2], [3, 4]]
        def total(a: int, b: int, c: int) -> int:
            return a + b + c


        print(list(map(total, *rows, [5, 6])))
    "});
}

#[test]
fn map_strict_on_newer_releases() {
    differential::compare_since(
        "3.14",
        indoc! {"
        def add(a: int, b: int) -> int:
            return a + b


        try:
            print(list(map(add, [1, 2], [1], strict=True)))
        except ValueError:
            print('ValueError')
        print(list(map(add, [1, 2], [1], strict=False)))
    "},
    );
}

#[test]
fn rejects_filter_with_an_untyped_lambda() {
    // ty types the lambda's parameter and result as `Unknown` when a filter
    // passes it, so the gate reports the parameter. Once ty types it, this
    // program should compile and match CPython, and this pin should move.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(list(filter(lambda value: value > 1, [1, 2, 3])))
    "}), @"
    input.py:1:26: error[dynamic-type] `value` has type Unknown
    ");
}

#[test]
fn map_and_filter_take_function_variables_and_containers() {
    differential::compare(indoc! {"
        def double(value: int) -> int:
            return value * 2


        def odd(value: int) -> bool:
            return value % 2 == 1


        apply = double
        print(list(map(apply, [1, 2])))
        print(list(filter(odd, range(4))))
        print(list(map(tuple, [[1], [2, 3]])))
        print(sorted(['bb', 'a'], key=len))
    "});
}

#[test]
fn reversed_list_reads_the_list_live() {
    differential::compare(indoc! {"
        values = [1, 2, 3]
        for value in reversed(values):
            print(value)
            if value == 3:
                values.append(9)
                values[0] = 7
        empty = []
        iterator = reversed(empty)
        empty.append(1)
        print(list(iterator), list(reversed(empty)))
        grown = [1, 2]
        iterator = reversed(grown)
        print(next(iterator))
        grown.pop()
        grown.pop()
        print(list(iterator), list(iterator))
    "});
}

#[test]
fn reversed_tuples_strings_and_bytes() {
    differential::compare(indoc! {"
        print(list(reversed((4, 5, 6))), list(reversed(())))
        print(list(reversed('héllo')), list(reversed(b'xyz')))
        print(list(reversed(range(0))), list(reversed('')))
    "});
}

#[test]
fn reversed_ranges_with_steps_and_big_bounds() {
    differential::compare(indoc! {"
        print(list(reversed(range(4))), list(reversed(range(0))))
        print(list(reversed(range(1, 10, 4))), list(reversed(range(10, 1, -4))))
        print(list(reversed(range(-7, 7, 5))), list(reversed(range(3, 3))))
        print(list(reversed(range(5, 1))), list(reversed(range(0, 9, -1))))
        print(list(reversed(range(2**70, 2**70 + 7, 3))))
        big = 2**64
        print(list(reversed(range(big, big - 10, -3))))
        print(list(reversed(range(5, -9223372036854775808, -9223372036854775808))))
    "});
}

#[test]
fn reversed_dicts_and_their_views() {
    differential::compare(indoc! {"
        scores = {'a': 1, 'b': 2, 'c': 3}
        print(list(reversed(scores)), list(reversed(scores.keys())))
        print(list(reversed(scores.values())), list(reversed(scores.items())))
        scores['b'] = 20
        print(list(reversed(scores.values())))
        del scores['a']
        print(list(reversed(scores.items())), list(reversed(scores.keys())))
    "});
}

#[test]
fn reversed_dict_changes_raise_runtime_error() {
    differential::compare(indoc! {"
        scores = {'a': 1, 'b': 2}
        try:
            for key in reversed(scores):
                print(key)
                scores['c'] = 3
        except RuntimeError:
            print('runtime error')
        values = {'x': 1}
        iterator = reversed(values.items())
        del values['x']
        try:
            next(iterator)
        except RuntimeError:
            print('removed')
        print(list(reversed(values.keys())))
    "});
}

#[test]
fn reversed_union_of_list_and_tuple() {
    differential::compare(indoc! {"
        def pick(flag: bool) -> list[int] | tuple[int, ...]:
            if flag:
                return [1, 2]
            return (3, 4)


        print(list(reversed(pick(True))), list(reversed(pick(False))))
    "});
}

#[test]
fn reversed_calls_dunder_reversed_at_the_call() {
    differential::compare(indoc! {"
        class Countdown:
            def __init__(self, count: int) -> None:
                self.count = count

            def __iter__(self) -> 'Countdown':
                return self

            def __next__(self) -> int:
                if self.count == 0:
                    raise StopIteration
                self.count -= 1
                return self.count


        class Rounds:
            def __reversed__(self) -> Countdown:
                print('reversed called')
                return Countdown(3)


        rounds = reversed(Rounds())
        print('made')
        print(list(rounds), list(rounds))
    "});
}

#[test]
fn reversed_reads_length_once_and_items_from_the_end() {
    differential::compare(indoc! {"
        class Letters:
            def __init__(self, items: list[str]) -> None:
                self.items = items

            def __len__(self) -> int:
                print('len')
                return len(self.items)

            def __getitem__(self, index: int) -> str:
                print('item', index)
                return self.items[index]


        letters = Letters(['a', 'b', 'c'])
        for letter in reversed(letters):
            print(letter)
        print(sum(1 for _ in reversed(Letters([]))))
    "});
}

#[test]
fn reversed_ends_at_index_error_or_stop_iteration() {
    differential::compare(indoc! {"
        class Gap:
            def __len__(self) -> int:
                return 4

            def __getitem__(self, index: int) -> int:
                if index == 1:
                    raise IndexError
                return index * 10


        class Stop:
            def __len__(self) -> int:
                return 4

            def __getitem__(self, index: int) -> int:
                if index == 2:
                    raise StopIteration
                return index


        print(list(reversed(Gap())), list(reversed(Stop())))
    "});
}

#[test]
fn reversed_ends_after_a_getitem_error() {
    differential::compare(indoc! {"
        class Flaky:
            def __len__(self) -> int:
                return 3

            def __getitem__(self, index: int) -> int:
                if index == 1:
                    raise ValueError('bad index')
                return index


        iterator = reversed(Flaky())
        print(next(iterator))
        try:
            next(iterator)
        except ValueError as error:
            print('error', error)
        print(list(iterator))
    "});
}

#[test]
fn reversed_in_consumers() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def gen(values: list[int]) -> Iterator[int]:
            yield from reversed(values)


        values = [1, 2, 3]
        print(sum(reversed(values)), any(reversed([0, 2])), all(reversed([1, 2])))
        print({v: i for i, v in enumerate(reversed(values))})
        print(set(reversed(values)) == {1, 2, 3})
        print(list(gen(values)))
        print(list(zip(reversed(values), reversed('ab'))))
        print(list(map(str, reversed(values))))
        print(list(filter(None, reversed([0, 1, 2]))))
        print(tuple(reversed(range(3))), list(enumerate(reversed(range(2)), 1)))
    "});
}

#[test]
fn rejects_reversed_of_a_set() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(list(reversed({1, 2})))
    "}), @"
    input.py:1:12: error[no-matching-overload] No overload of constructor `reversed.__new__` matches arguments
    ");
}

#[test]
fn a_function_that_raises_stop_iteration_ends_the_iterator() {
    differential::compare_unordered(include_str!("../fixtures/lazy_builtins_stop.py"));
}

#[test]
fn iter_calls_a_function_until_it_returns_the_sentinel() {
    differential::compare(include_str!("../fixtures/iter_sentinel.py"));
}

#[test]
fn iter_drops_the_sentinel_when_a_nested_call_ends_the_iterator() {
    differential::compare(indoc! {r#"
        log: list[str] = []


        class End:
            def __del__(self) -> None:
                log.append("del")


        depth = 0


        def step() -> object:
            global depth
            depth += 1
            if depth == 2:
                raise StopIteration
            if depth == 1:
                print(next(iterator, None), log)
            return depth


        iterator = iter(step, End())
        print(next(iterator, "end"), log)
        print(next(iterator, "end"), log)
    "#});
}

#[test]
fn iter_drops_the_stop_iteration_before_the_sentinel() {
    differential::compare(indoc! {r#"
        class Token:
            def __init__(self, name: str) -> None:
                self.name = name

            def __del__(self) -> None:
                print("drop", self.name)


        def step() -> int:
            raise StopIteration(Token("payload"))


        iterator = iter(step, Token("sentinel"))
        print(next(iterator, "end"))
    "#});
}

#[test]
fn rejects_iter_with_a_sentinel_as_the_function_of_map() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def step() -> int:
            return 0


        items: list[object] = list(map(iter, [step], [0]))
        print(len(items))
    "}), @"input.py:5:32: error[unsupported-operation] `iter` with a sentinel as a function that another builtin calls is not supported");
}

#[test]
fn rejects_an_iterable_as_the_sentinel_of_iter() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterable


        def step() -> int:
            return 1


        def run(stop: Iterable[int]) -> None:
            print(next(iter(step, stop)))


        run([2])
    "}), @"input.py:9:27: error[unsupported-syntax] `Iterable` value outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet");
}
