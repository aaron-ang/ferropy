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
    input.py:3:11: error[dynamic-type] `a` has type Any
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
fn rejects_a_zip_held_by_an_object() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator


        class Keeper:
            def __init__(self, pairs: Iterator[tuple[int, int]]) -> None:
                self.pairs = pairs


        def run() -> None:
            pairs = zip(range(3), range(3))
            keeper = Keeper(pairs)
            print(next(pairs))
            print(list(keeper.pairs))


        run()
    "}), @"
    input.py:6:22: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    ");
}
