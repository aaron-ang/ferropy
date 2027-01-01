use indoc::{formatdoc, indoc};

use crate::{differential, support};

#[test]
fn set_displays_and_methods() {
    differential::compare_unordered(indoc! {r#"
        def make(n: int) -> set[int]:
            result = set()
            for i in range(n):
                result.add(i * 7)
            return result


        s = make(20)
        print(s, len(s))
        for i in range(0, 20, 3):
            s.discard(i * 7)
        s.remove(133)
        print(s, len(s))
        total = 0
        for x in s:
            total += x
        print(total)
        before = s.copy()
        x = s.pop()
        print(x in before, x in s, len(s), s | {x} == before)
        t = s.copy()
        t.clear()
        print(t, s.isdisjoint(t), before.issuperset([7, 14]), before.issubset([7, 14, 28, 35, 49, 56, 70, 77, 91]))
        u = {3, 1, 2}
        u.update([10, 2], (18,), {26: "a"})
        print(u, u.union([1, 99]), u.intersection([2, 3, 4], {3}), u.difference({1}, [2]))
        print(u.symmetric_difference([1, 50]))
        u.intersection_update([1, 2, 3, 10, 18], {1, 2, 10, 18})
        u.difference_update([2])
        u.symmetric_difference_update((1, 7))
        print(u)
        f = frozenset([5, 13, 21, 5])
        print(f, f.union({1}), f.copy(), frozenset(), set(), frozenset(f), set(f))
        print(set([1, 1, 2]), set((3, 3)), set({4: 'v'}))
        print(repr({1.5, (1, "a"), -1, -2}), str(frozenset({frozenset({1})})))
        print(f"{u} {f!r}", [u, f], {"k": u})
        print(isinstance(u, set), isinstance(f, frozenset), isinstance(f, set))
        print(hash(f) == hash(frozenset([21, 13, 5])), hash(frozenset()) == hash(frozenset([])))
    "#});
}

#[test]
fn sets_of_ranges_and_dict_views() {
    differential::compare_unordered(indoc! {"
        ages = {'ann': 3, 'bob': 5}
        print(set(range(4)), frozenset(range(5, 0, -2)), set(ages.keys()), set(ages.values()))
        print({1}.union(range(3), ages.values()), {('ann', 3)}.issubset(ages.items()))
        names = {'ann', 'cid'}
        names.update(ages.keys())
        print(names, names.difference(ages.keys()), len(set(ages.items())))
    "});
}

#[test]
fn set_operators() {
    differential::compare_unordered(indoc! {"
        def show(label: str, s: set[int] | frozenset[int]) -> None:
            print(label, s)


        a = {1, 9, 17, 25, 33}
        b = {3, 9, 33, 41}
        f = frozenset({9, 50})
        show('|', a | b)
        show('&', a & b)
        show('-', a - b)
        show('^', a ^ b)
        show('f|', f | a)
        show('f&', f & a)
        print(a == b, a != b, a < a | b, a <= a, a > a, b >= {3}, f == frozenset([50, 9]), {9, 50} == f)
        print(1 in a, 2 not in a, 9 in f, 3 in {1, 2, 3}, 4 not in {4})
        c = a
        c |= b
        print(a is not None, a)
        c &= {1, 3, 9, 41, 99}
        print(a)
        c -= {41}
        print(a)
        c ^= {1, 1000}
        print(a, c)
        c ^= c
        print(a)
        d = {5, 6}
        d |= d
        d &= d
        print(d)
        d -= d
        print(d)
        g = f
        g |= {7}
        print(f, g)
        grid = [{1}, {2}]
        grid[0] |= {8, 16}
        print(grid)
    "});
}

#[test]
fn equal_numbers_are_one_element() {
    differential::compare_unordered(indoc! {"
        print({2305843009213693951, 1, 33, 2305843009213693952, 1.5, 5, (1, 2), 9, 17, -2, -1})
        print({0.5, 1.0, 0.0, -0.0, 1e300, 1e-300, 1.25})
        print({1j, 3j, -1j, 1.0, 1, 0j, -0j})
        print({(1, (2, 3)), (1, 2, 3), (), ('a',), frozenset({1, 2})})
        print({True, 1, 1.0}, {False, 0, 0.0, -0.0}, {(1, 2.0), (True, 2)})
        print(len({1, 1.0, True, 1 + 0j}), frozenset({1, 2}) in {frozenset({2.0, 1.0})})
    "});
}

#[test]
fn numbers_hash_as_documented() {
    differential::compare(indoc! {"
        print(hash(0), hash(-1), hash(-2), hash(2305843009213693951), hash(2305843009213693952))
        print(hash(-2305843009213693953), hash(1000000000000000000000000000000), hash(-1000000000000000000000000000000))
        print(hash(True), hash(False), hash(1.0), hash(0.5), hash(-1.5), hash(0.1), hash(1e300))
        print(hash(1e309), hash(-1e309), hash(5e-324), hash(-0.0))
        print(hash(1j), hash(1.5 - 2.5j), hash(-1 + 0j), hash(0.1 + 0.2j))
    "});
}

#[test]
fn none_strings_and_tuples_in_sets() {
    differential::compare_unordered(indoc! {"
        def f(x: int | None) -> None:
            s = {None, 0, -1, 1.5, (None, 2), x}
            s.add(None)
            s.discard(x)
            print(s, None in s, hash(None) == hash(None), hash(x) == hash(x))


        f(None)
        f(8)
        words = set(['apple', 'banana', 'cherry'])
        for word in ['date', 'elder', 'fig', 'grape', 'kiwi', 'lemon', 'mango']:
            words.add(word)
        print(words)
        words.discard('banana')
        words.remove('fig')
        words.add('nectarine')
        print(words, 'kiwi' in words, 'fig' in words)
        more = frozenset(words) | {'olive oil', 'pa-paya', 'quince!', 'r', 's', 't', 'u', 'v'}
        print(more, len(more))
        print(hash('apple') == hash('apple'), hash(('apple', 1)) == hash(('apple', 1.0)))
        print({'', 'x', 'ab-c', 'é', '日本', 'a', 'b', 'c'}, {'it\\'s', 'a, b', '{c}'})
    "});
}

// A loop may change a set if it stops before the next step, and operations
// that leave the elements as they were are not changes. Native code raises
// after any change to the elements, so only changes of size compare with
// CPython.
#[test]
fn in_place_methods_take_iterables_that_change_the_set() {
    differential::compare(indoc! {"
        def change(s: set[int], n: int) -> int:
            if n == 2:
                s.remove(1)
                s.add(9)
            return n


        s = {1, 2}
        s.intersection_update(change(s, n) for n in [1, 2])
        print(sorted(s))
        s = {1, 2}
        s.difference_update(change(s, n) for n in [3, 2])
        print(sorted(s))
        s = {1, 2}
        s.symmetric_difference_update(change(s, n) for n in [3, 2])
        print(sorted(s))
        s = {1, 2}
        s.update(change(s, n) for n in [3, 2])
        print(sorted(s))
    "});
}

#[test]
fn changes_while_iterating() {
    differential::compare(indoc! {"
        s: set[int] = {0, 1, 2}
        n = 0
        for x in s:
            s.add(0)
            s.discard(9)
            s |= {1}
            s &= {0, 1, 2, 3}
            s -= {9}
            s ^= set()
            s.update([2])
            s.intersection_update({0, 1, 2})
            s.difference_update([7])
            s.symmetric_difference_update([])
            n += 1
        print(n, sorted(s))
        for x in s:
            s.remove(x)
            s.add(x + 100)
            break
        print(len(s))
        ints = {1}
        ints &= {1.0}
        floats = {1.0}
        floats.intersection_update([1])
        print(ints, floats)
    "});
    let changes = [
        "s.add(10)",
        "s.remove(x)",
        "s.discard(x)",
        "s.pop()",
        "s.clear()",
        "s.update([10])",
        "s |= {10}",
        "s &= {x}",
        "s -= {x}",
        "s ^= {10}",
        "s.intersection_update([x])",
        "s.difference_update([x])",
        "s.symmetric_difference_update([x])",
    ]
    .map(|change| (change, 1));
    let cases: Vec<String> = changes
        .into_iter()
        .chain([("s.add(10)", 3)])
        .map(|(change, step)| {
            formatdoc! {"
                s: set[int] = {{0, 1, 2}}
                n = 0
                for x in s:
                    n += 1
                    if n == {step}:
                        {change}
            "}
        })
        .collect();
    differential::compare_errors(&cases);
}

support::per_release!(default: same_size_changes_end_set_loops);

// CPython checks only the size, so it finishes these loops.
fn same_size_changes_end_set_loops(python: &str) {
    for (change, step) in [("s.remove(x)", 1), ("s.pop()", 3)] {
        let program = formatdoc! {"
            s: set[int] = {{0, 1, 2}}
            n = 0
            for x in s:
                n += 1
                if n == {step}:
                    {change}
                    s.add(10)
            print(n)
        "};
        // The traceback around the error names temporary paths.
        differential::native_fails(
            &program,
            python,
            "RuntimeError: set changed during iteration",
        );
    }
}

support::per_release!(issubset_stops_once_it_finds_every_element);

// CPython 3.11 hashes every element of the iterable first, so it raises
// here. Native code follows 3.12 and later on every release.
fn issubset_stops_once_it_finds_every_element(python: &str) {
    differential::native_prints("print({1}.issubset([1, []]))\n", python, "True\n");
}

#[test]
fn set_errors_match_cpython() {
    differential::compare_errors(&[
        indoc! {"
            s = {1}
            s.remove(2)
        "},
        indoc! {"
            s = {(1, 'a')}
            s.remove((1, 'b'))
        "},
        indoc! {"
            s: set[int] = set()
            s.pop()
        "},
        indoc! {"
            s: set[int] = {1, 2}
            for x in s:
                s.add(x + 10)
        "},
        "s = set([[1], [2]])",
        "f = frozenset([{1: 2}])",
        indoc! {"
            s = {1}
            s.update([[1]])
        "},
        "print({1}.union([[1]]))",
        "print({1}.issubset([[1]]))",
        "print({1}.intersection([[1]]))",
        "print(hash(([1], 2)))",
        "print({1}.issuperset([[1]]))",
        "print({1}.isdisjoint([[1]]))",
        "print({1}.difference([[1]]))",
        "print({1}.symmetric_difference([[1]]))",
        indoc! {"
            s = {1}
            s.difference_update([[1]])
        "},
        indoc! {"
            s = {1}
            s.symmetric_difference_update([[1]])
        "},
        indoc! {"
            s = {1}
            s.intersection_update([[1]])
        "},
        indoc! {"
            s = {frozenset({1})}
            s.remove(frozenset({2}))
        "},
    ]);
}

#[test]
fn set_methods_take_every_kind_of_operand() {
    // A set needle matches the equal frozenset.
    differential::compare_unordered(indoc! {"
        s = {frozenset({1}), 2, 3}
        print({1} in s, {5} in s)
        s.discard({1})
        s.add(frozenset({1}))
        s.remove({1})
        print(s)
        f = frozenset({1, 2, 3, 4})
        d = {2: 'a', 9: 'b'}
        print(f.intersection({2, 3}), f.difference({2}), f.isdisjoint({7}))
        print(f.issubset({1, 2, 3, 4, 5}), f.issuperset({1}))
        print({1, 2}.difference(d), {2, 3}.intersection(d), {5}.isdisjoint(d))
        print({9}.issuperset(d), {2}.issubset(d))
    "});
}

#[test]
fn rejects_what_sets_cannot_reproduce() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(items: list[int]) -> None:
            print({items, 1})
            s = {1}
            s.add(items)
            print(items in s)
    "}), @"
    input.py:2:12: error[unhashable-type] `items` has type list[int], which is not provably hashable
    input.py:4:11: error[unhashable-type] `items` has type list[int], which is not provably hashable
    input.py:5:11: error[unhashable-type] `items` has type list[int], which is not provably hashable
    ");
}

#[test]
fn sets_in_comprehensions_and_conditional_expressions() {
    differential::compare_unordered(indoc! {"
        x = 1
        print(set([y for y in {9, 1, 25, 17, 33}]))
        print(set([a + b for a in {1, 9, 17} for b in {17, 9, 1}]))
        print({v: v * 2 for v in {5}})
        total = 0
        for z in (w for w in {9, 1, 25, 17, 34}):
            total += z
        print(total)
        print({1, 9, 17} if {17, 9, 1} else 0)
        print({3, 11, 19} if x else {19, 11, 3}, {11, 3, 19})
        total = 0
        for q in ({2, 10, 18} if x else {18, 10, 2}):
            total += q
        print(total)
    "});
}

#[test]
fn operands_that_change_the_set_while_a_method_reads_them() {
    differential::compare(include_str!("../fixtures/set_changing_operands.py"));
}

#[test]
fn set_methods_release_their_operands_before_the_expression_continues() {
    differential::compare(include_str!("../fixtures/set_operand_finalizers.py"));
}

#[test]
fn methods_start_each_operand_when_they_reach_it() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        def identity(d: dict[int, int]) -> dict[int, int]:
            return d


        def grow(d: dict[int, int]) -> list[int]:
            d[len(d) + 1] = 0
            return [100]


        def through(d: dict[int, int], items: Iterable[int]) -> set[int]:
            s = {0}
            s.update(items, grow(d))
            return s


        d = {1: 10}
        s = {0}
        s.update(identity(d), grow(d))
        print(sorted(s))
        s.update(d.keys(), grow(d))
        print(sorted(s))
        s.update(d.values(), grow(d))
        print(sorted(s))
        print(sorted(s.union(d.keys(), grow(d))), sorted(s.difference(d.keys(), grow(d))))
        print(sorted(s.intersection(d.keys(), d.keys())), len({(1, 10)}.union(d.items(), [(grow(d)[0], 0)])))
        print(sorted(through(d, d.keys())), sorted(through(d, d)), sorted(through(d, range(3))))
        print(sorted({-1}.difference(identity(d))), sorted({1, 50}.difference(identity(d), range(60))))
        s.difference_update(d.keys(), grow(d))
        s.intersection_update(d, d.keys(), grow(d))
        print(sorted(s))
    "});
}

#[test]
fn methods_know_the_set_that_an_iterable_parameter_receives() {
    differential::compare(indoc! {"
        from collections.abc import Iterable


        def update(s: set[int], xs: Iterable[int]) -> None:
            s.update(xs, xs)


        def intersect(s: set[int], xs: Iterable[int]) -> None:
            s.intersection_update(xs)


        def subtract(s: set[int], xs: Iterable[int], ys: Iterable[int] = ()) -> None:
            s.difference_update(xs, ys)


        def toggle(s: set[int], xs: Iterable[int]) -> None:
            s.symmetric_difference_update(xs)


        def compare(s: set[int], xs: Iterable[int]) -> None:
            print(sorted(s.union(xs)), sorted(s.intersection(xs)), sorted(s.difference(xs)))
            print(sorted(s.symmetric_difference(xs)), s.issubset(xs), s.issuperset(xs), s.isdisjoint(xs))


        s = {1, 2, 3}
        compare(s, s)
        compare(s, frozenset(s))
        compare(s, {1: 0, 5: 0})
        compare(set(), set())
        update(s, s)
        intersect(s, s)
        print(sorted(s))
        toggle(s, s)
        print(s)
        s = {1, 2, 3}
        subtract(s, s)
        print(s)
        s = {1, 2, 3}
        subtract(s, [3], s)
        print(s)
        s = {1, 2, 3}
        try:
            subtract(s, (x for x in s))
        except RuntimeError:
            print('changed', len(s))
    "});
}

// `x` has the type of the parameter and that of the test, in either order.
#[test]
fn values_are_hashable_through_one_type_of_an_intersection() {
    differential::compare_since(
        "3.13",
        indoc! {"
            from typing import TypeIs


            def plain(x: tuple[object, ...]) -> TypeIs[tuple[int | str, ...]]:
                return True


            def nested(x: tuple[object, ...]) -> TypeIs[tuple[int | list[int], ...]]:
                return True


            def first(x: tuple[int | list[int], ...]) -> None:
                if plain(x):
                    print({x})


            def last(x: tuple[int | str, ...]) -> None:
                if nested(x):
                    print({x})


            first((1,))
            last((1, 'a'))
        "},
    );
}
