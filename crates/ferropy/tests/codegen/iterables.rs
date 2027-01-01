use indoc::indoc;

use crate::differential;

#[test]
fn iterable_parameters_accept_every_iterable() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        def total(values: Iterable[int]) -> int:
            n = 0
            for value in values:
                n += value
            return n


        def joined(values: Iterable[str]) -> str:
            text = ''
            for value in values:
                text += value + '.'
            return text


        def pairs(items: Iterable[tuple[str, int]]) -> None:
            for name, count in items:
                print(name, count)


        scores = {1: 10, 2: 20}
        print(total([1, 2]), total((3, 4)), total(range(5)), total(range(2, 9, 3)))
        print(total(scores), total(scores.keys()), total(scores.values()))
        print(total({6}), total(frozenset([7])), total(x * 2 for x in range(3)))
        print(joined('abc'), joined(['de', 'f']))
        pairs({'a': 1, 'b': 2}.items())
        pairs([('c', 3)])
        mixed: list[int] | tuple[int, ...] = [8, 9] if total(scores) > 2 else (1,)
        print(total(mixed))
    "});
}

#[test]
fn iterable_parameters_restart_containers_and_share_generators() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        def twice(values: Iterable[int], grown: list[int]) -> list[int]:
            seen = []
            for value in values:
                seen.append(value)
            grown.append(len(seen))
            for value in values:
                seen.append(value)
            return seen


        def passes(values: Iterable[int]) -> None:
            print([v for v in values], [v * 10 for v in values])


        numbers = [1, 2]
        print(twice(numbers, numbers))
        print(numbers)
        print(twice((x for x in [5, 6, 7]), []))
        passes(range(3))
        passes(x for x in range(3))
    "});
}

#[test]
fn iterables_pass_on_and_return() {
    differential::compare(indoc! {"
        from collections.abc import Callable, Iterable


        def total(values: Iterable[int]) -> int:
            n = 0
            for value in values:
                n += value
            return n


        def forward(values: Iterable[int], depth: int) -> int:
            if depth == 0:
                return total(values)
            return forward(values, depth - 1)


        def same(values: Iterable[int]) -> Iterable[int]:
            return values


        def counts(n: int) -> Iterable[int]:
            return range(n)


        def keys(d: dict[str, int]) -> Iterable[str]:
            return d.keys()


        def tuples(flag: bool) -> Iterable[int]:
            if flag:
                return [1, 2]
            return (3,)


        def apply(f: Callable[[Iterable[int]], int], values: list[int]) -> int:
            return f(values)


        def defaulted(values: Iterable[int] = ()) -> int:
            return total(values)


        print(forward([1, 2, 3], 3), forward(range(4), 2), forward((x for x in [5]), 1))
        print(total(same([6, 7])), total(counts(4)), total(tuples(True)), total(tuples(False)))
        letters = {'a': 1}
        view = keys(letters)
        letters['b'] = 2
        print(sorted(view))
        print(apply(total, [8]), apply(lambda values: total(values) + 1, [9]))
        print(defaulted(), defaulted(values=range(3)), defaulted(values={1: 2}.values()))
        held: Iterable[int] = [4, 5]
        print(total(held))
        held = (6,)
        print(total(held))
    "});
}

#[test]
fn iterables_in_callables_globals_and_closures() {
    differential::compare(indoc! {"
        from collections.abc import Callable, Iterable


        def total(values: Iterable[int]) -> int:
            n = 0
            for value in values:
                n += value
            return n


        def counts(n: int) -> Iterable[int]:
            return range(n)


        def calls(f: Callable[[Iterable[int]], int], values: Iterable[int]) -> int:
            return f(values) + f(range(3)) + f({4: 5}.keys())


        def nested(values: Iterable[int]) -> int:
            def inner() -> int:
                return total(values)
            return inner() + inner()


        def unpacked(values: Iterable[int] = ()) -> int:
            return total(values)


        held: Iterable[int] = (x for x in range(4))
        listed: Iterable[int] = [1, 2]


        def globals() -> int:
            return total(held) + total(held) + total(listed)


        def reads_later() -> int:
            return total(later)


        print(calls(total, [6]), calls(lambda values: total(values), (7,)))
        print(nested([1, 2]), nested(x for x in [3, 4]))
        print(unpacked(**{'values': [8, 9]}), unpacked(**{'values': (1,)}))
        print(globals())
        later: Iterable[int] = (x for x in range(3))
        print(reads_later())
        later = (x for x in range(5))
        for value in held:
            print(value)
        print([value for value in later], total(later))
        g = (x for x in range(4))
        alias = g
        for value in alias:
            print(value)
        for value in counts(3):
            print(value)
    "});
}

#[test]
fn iterables_in_cells_and_passed_generators() {
    differential::compare(indoc! {"
        from collections.abc import Callable, Iterable


        def total(values: Iterable[int]) -> int:
            n = 0
            for value in values:
                n += value
            return n


        def calls(f: Callable[[Iterable[int]], int], values: list[int]) -> int:
            return f(x * 2 for x in values)


        def rebound(values: Iterable[int]) -> int:
            def inner() -> int:
                return total(values)

            values = (v + 1 for v in values)
            return inner()


        def deleted(values: Iterable[int]) -> list[int]:
            shared = (v for v in values)
            del values
            return [v for v in shared]


        print(calls(total, [1, 2]))
        print(rebound([1, 2]), rebound(x for x in [3]))
        print(deleted([4, 5]), deleted(range(2)))
    "});
}

#[test]
fn iterable_parameters_restart_sets_and_strings() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        def twice(values: Iterable[int], grown: set[int]) -> None:
            first = 0
            for value in values:
                first += value
            grown.add(10)
            second = 0
            for value in values:
                second += value
            print(first, second)


        def letters(values: Iterable[str]) -> None:
            print([c for c in values], [c + c for c in values])


        numbers = {1}
        twice(numbers, numbers)
        twice(frozenset([2]), set())
        letters('ab')
    "});
}

#[test]
fn iterable_parameters_in_consumers() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        def consume(values: Iterable[int]) -> None:
            print(sorted(values), min(values), max(values), max(values, key=lambda v: -v))
            print(sorted(set(values)), len(frozenset(values)))
            merged = {100}
            merged.update(values)
            print(sorted(merged))
            print([v * 2 for v in values], {v: v for v in values}, sorted({v for v in values}))
            alias = values
            for value in alias:
                print(value)


        consume([3, 1, 2])
        consume(range(3))
        consume({4: 'a'})
    "});
}

#[test]
fn iterable_parameter_errors() {
    differential::compare_error(indoc! {"
        from collections.abc import Iterable


        def grow(d: dict[str, int], keys: Iterable[str]) -> None:
            for key in keys:
                d[key + 'x'] = 1


        d = {'a': 1}
        grow(d, d)
    "});
    differential::compare_error(indoc! {"
        from collections.abc import Iterable


        def show(values: Iterable[int]) -> None:
            for value in values:
                print(value)


        show(10 // x for x in [5, 0, 1])
    "});
}

#[test]
fn rejects_misplaced_iterables() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterable


        def misplaced(values: Iterable[int]) -> None:
            print(values)
            print(enumerate(values))
            held = values
            held = [1]


        def optional(values: Iterable[int] | None) -> None:
            pass


        def nested(values: list[Iterable[int]]) -> None:
            pass


        def apply(f: Callable[[Iterable[int]], str], values: list[int]) -> str:
            return f(values)


        misplaced([1])
        stored: Iterable[int] = bytearray(3)
        print(apply(repr, [1]))
    "}), @"
    input.py:5:11: error[unsupported-syntax] `Iterable` value outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:7:5: error[unsupported-syntax] variable `held` that holds an `Iterable` value and another value is not supported
    input.py:11:22: error[unsupported-type] `Iterable[int] | None` has type Iterable[int] | None
    input.py:15:20: error[unsupported-type] `list[Iterable[int]]` has type list[Iterable[int]]
    input.py:24:25: error[unsupported-type] `bytearray(3)` has type bytearray
    input.py:25:13: error[unsupported-operation] builtin function value that takes an `Iterable` is not supported
    ");
}

#[test]
fn variables_that_hold_generators_and_iterables() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterable

        def passes(ys: Iterable[int], c: bool) -> None:
            n = ys
            if c:
                n = (x for x in [7, 8])
            for x in n:
                print(x)
            for x in n:
                print("again", x)

        def keep(ys: Iterable[int]) -> None:
            global kept
            kept = ys

        passes([1, 5], True)
        passes([1, 5], False)
        kept: Iterable[int] = (x for x in [1, 2])
        for x in kept:
            print(x)
        keep([3, 4])
        for x in kept:
            print(x)
        for x in kept:
            print("again", x)
    "#});
}

#[test]
fn every_form_iterates_every_iterable() {
    differential::compare(include_str!("../fixtures/iteration_forms.py"));
}

#[test]
fn unions_of_iterables_iterate() {
    differential::compare(include_str!("../fixtures/iteration_unions.py"));
}

#[test]
fn a_call_keeps_the_iterable_that_it_reads() {
    differential::compare(include_str!("../fixtures/iterable_argument_lifetime.py"));
}

#[test]
fn unpacking_a_pass_checks_its_length() {
    differential::compare_error("a, b = range(3)\n");
    differential::compare_error("a, b = (i for i in range(1))\n");
}

#[test]
fn membership_in_a_range() {
    differential::compare(include_str!("../fixtures/range_membership.py"));
}

#[test]
fn membership_in_a_dict_view_hashes_the_key() {
    differential::compare(indoc! {"
        d: dict[object, object] = {1: [1]}
        for key in [1, 2, [1]]:
            for value in [[1], 1]:
                try:
                    print(key in d.keys(), (key, value) in d.items())
                except TypeError:
                    print('unhashable', key)
    "});
}

#[test]
fn membership_in_a_generator_expression_ignores_other_iterators() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        class Odd:
            def __iter__(self) -> Iterator[int]:
                return self

            def __next__(self) -> int:
                raise StopIteration

            def __contains__(self, value: object) -> bool:
                return True


        print(1 in Odd(), 1 in (n for n in range(3)), 5 in (n for n in range(3)))
    "});
}

#[test]
fn rejects_membership_that_loses_contains() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterable, Iterator


        class Odd:
            def __iter__(self) -> Iterator[int]:
                return self

            def __next__(self) -> int:
                raise StopIteration

            def __contains__(self, value: object) -> bool:
                return True


        def held(items: Iterable[int], stream: Iterator[int]) -> None:
            print(1 in items, 1 in stream)


        held([1], Odd())
    "}), @"
    input.py:16:16: error[unsupported-syntax] `Iterable` value outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:16:23: error[unsupported-syntax] `in` on an iterator that can be a `Odd` object with a `__contains__` is not supported
    ");
}

#[test]
fn first_class_range_values() {
    differential::compare(indoc! {"
        class Box:
            def __init__(self, r: range) -> None:
                self.r = r

        def make(start: int, stop: int, step: int) -> range:
            return range(start, stop, step)

        def describe(r: range) -> tuple[int, int, int, int, bool, str]:
            return (r.start, r.stop, r.step, len(r), bool(r), repr(r))

        r1 = range(5)
        r2 = range(2, 10, 2)
        r3 = make(10, 0, -3)
        empty1 = range(5, 2)
        empty2 = range(0, 0, 5)
        box = Box(r2)

        print(describe(r1))
        print(describe(r2))
        print(describe(r3))
        print(describe(empty1))
        print(describe(box.r))

        ranges: list[range] = [r1, r2, r3, empty1]
        for r in ranges:
            print(list(r), list(reversed(r)))

        a, b, c, d = r2
        print(a, b, c, d)

        print(r2[0], r2[-1], r2[2], r3[1], r3[-2])
        print(repr(r2[1:3]), list(r2[1:3]))
        print(repr(r2[::-1]), list(r2[::-1]))
        print(repr(r1[1:10:2]), list(r1[1:10:2]))
        print(repr(r3[1:10:2]), list(r3[1:10:2]))
        print(repr(empty1[1:3]), list(empty1[1:3]))

        big = range(0, 10**30, 3)
        print(big[10**25], repr(big[10**25 : 10**25 + 4 : 2]))

        print(4 in r2, 5 in r2, 4.0 in r2, 4.5 in r2, True in r1, 'a' in r1)
        print(r2.count(4), r2.count(5), r1.count(True))
        print(r2.index(6), r3.index(4), r1.index(True))

        print(empty1 == empty2, range(0, 1, 2) == range(0, 1, 5), range(0, 4, 2) == range(0, 3, 2))
        def eq_obj(r: range, x: object) -> bool:
            return r == x

        print(range(0, 4, 2) == range(0, 5, 2), eq_obj(r1, [0, 1, 2, 3, 4]), eq_obj(r1, range(5)))

        seen: dict[range, str] = {empty1: 'empty', range(0, 1, 2): 'one', r2: 'evens'}
        print(seen[empty2], seen[range(0, 1, 9)], seen[range(2, 9, 2)])
        print(len({empty1, empty2, range(0, 1, 2), range(0, 1, 5)}))
        print(isinstance(r1, range), type(r1) is range)
    "});
}

#[test]
fn first_class_range_errors() {
    differential::compare(indoc! {"
        r = range(2, 10, 2)
        for idx in [4, -5]:
            try:
                print(r[idx])
            except IndexError:
                print('index error', idx)
        try:
            print(r[::0])
        except ValueError:
            print('slice zero step')
        try:
            print(range(1, 5, 0))
        except ValueError:
            print('range zero step')
        for missing in [3, 10, -2]:
            try:
                print(r.index(missing))
            except ValueError:
                print('not in range', missing)
    "});
}

#[test]
fn first_class_dict_views() {
    differential::compare(indoc! {"
        from collections.abc import ItemsView, KeysView, ValuesView

        class Holder:
            def __init__(self, d: dict[str, int]) -> None:
                self.k = d.keys()
                self.v = d.values()
                self.i = d.items()

        def get_keys(d: dict[str, int]) -> KeysView[str]:
            return d.keys()

        def eq_obj(a: object, b: object) -> bool:
            return a == b

        d: dict[str, int] = {'a': 1, 'b': 2}
        ks = d.keys()
        vs = d.values()
        its = d.items()
        h = Holder(d)

        print(len(ks), len(vs), len(its), bool(ks), bool(vs), bool(its))
        print(repr(ks), repr(vs), repr(its))
        print(list(ks), list(vs), list(its))
        print(list(reversed(ks)), list(reversed(vs)), list(reversed(its)))
        print('a' in ks, 'z' in ks, 2 in vs, 9 in vs, ('a', 1) in its, ('a', 2) in its)

        # Live mutations reflected through stored views
        d['c'] = 3
        d['a'] = 10
        del d['b']
        print(len(ks), list(ks), list(vs), list(its))
        print(list(h.k), list(h.v), list(h.i))

        # Empty dict views
        empty: dict[str, int] = {}
        ek = get_keys(empty)
        ev = empty.values()
        ei = empty.items()
        print(len(ek), bool(ek), repr(ek), repr(ev), repr(ei))

        # Equality: keys/items are set-like, values compare by identity
        d2: dict[str, int] = {'c': 3, 'a': 10}
        print(ks == d2.keys(), ks == {'a', 'c'}, {'a', 'c'} == ks, ks == frozenset(['a', 'c']))
        print(ks != {'a'}, its == d2.items(), its == {('a', 10), ('c', 3)})
        print(eq_obj(ks, ['a', 'c']), eq_obj(vs, vs), eq_obj(d.values(), d.values()))

        # Set operations on keys and items (both directions, various iterables)
        print(sorted(ks | {'d', 'a'}), sorted({'d'} | ks))
        print(sorted(ks & {'a', 'z'}), sorted(['c', 'z'] & ks))
        print(sorted(ks - {'a'}), sorted({'a', 'z'} - ks))
        print(sorted(ks ^ {'a', 'z'}), sorted(['a', 'z'] ^ ks))
        print(sorted(its & {('a', 10), ('x', 0)}))
        print(sorted(its | {('z', 99)}))
        print(sorted(its - {('a', 10)}))
        print(sorted(its ^ {('a', 10), ('z', 99)}))

        # Set ordering on keys and items
        print(ks <= {'a', 'c'}, ks < {'a', 'c'}, ks < {'a', 'c', 'd'})
        print(ks >= {'a'}, ks > {'a'}, {'a'} < ks, {'a', 'c'} <= ks)
        print(its <= {('a', 10), ('c', 3)}, its < {('a', 10), ('c', 3), ('d', 4)})
        print(ks.isdisjoint(['x', 'y']), ks.isdisjoint(['c', 'y']))
        print(its.isdisjoint([('x', 1)]), its.isdisjoint([('c', 3)]))
    "});
}

#[test]
fn first_class_dict_view_errors_and_cycles() {
    differential::compare(indoc! {"
        d: dict[str, int] = {'a': 1, 'b': 2}
        ks = d.keys()
        try:
            for k in ks:
                d['c'] = 3
        except RuntimeError:
            print('mutated keys')

        d2: dict[str, int] = {'a': 1, 'b': 2}
        vs = d2.values()
        try:
            for _ in vs:
                del d2['b']
        except RuntimeError:
            print('mutated values')

        cyc: dict[str, object] = {}
        cyc['self'] = cyc
        print(repr(cyc.values()))
        print(repr(cyc.items()))
    "});
}
