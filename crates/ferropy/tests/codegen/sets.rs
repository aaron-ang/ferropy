use indoc::indoc;

use crate::differential::{self, assert_translation, assert_unordered_translation};

#[test]
fn set_displays_and_methods() {
    assert_unordered_translation!(indoc! {r#"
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
fn set_operators() {
    assert_unordered_translation!(indoc! {"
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
    assert_unordered_translation!(indoc! {"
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
    assert_translation!(indoc! {"
        print(hash(0), hash(-1), hash(-2), hash(2305843009213693951), hash(2305843009213693952))
        print(hash(-2305843009213693953), hash(1000000000000000000000000000000), hash(-1000000000000000000000000000000))
        print(hash(True), hash(False), hash(1.0), hash(0.5), hash(-1.5), hash(0.1), hash(1e300))
        print(hash(1e309), hash(-1e309), hash(5e-324), hash(-0.0))
        print(hash(1j), hash(1.5 - 2.5j), hash(-1 + 0j), hash(0.1 + 0.2j))
    "});
}

#[test]
fn none_strings_and_tuples_in_sets() {
    assert_unordered_translation!(indoc! {"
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

#[test]
fn set_errors_match_cpython() {
    differential::compare_messages("s = {1}\ns.remove(2)\n");
    differential::compare_messages("s = {(1, 'a')}\ns.remove((1, 'b'))\n");
    differential::compare_messages("s: set[int] = set()\ns.pop()\n");
    differential::compare_messages("s: set[int] = {1, 2}\nfor x in s:\n    s.add(x + 10)\n");
    differential::compare_messages("s = set([[1], [2]])\n");
    differential::compare_messages("f = frozenset([{1: 2}])\n");
    differential::compare_messages("s = {1}\ns.update([[1]])\n");
    differential::compare_messages("print({1}.union([[1]]))\n");
    differential::compare_messages("print({1}.issubset([[1]]))\n");
    differential::compare_messages("print({1}.intersection([[1]]))\n");
    differential::compare_messages("print(hash(([1], 2)))\n");
    // Python 3.11 hashes every item before it compares.
    differential::compare_messages("print({1}.issubset([1, [2]]))\n");
    differential::compare_messages("print({1}.issuperset([[1]]))\n");
    differential::compare_messages("print({1}.isdisjoint([[1]]))\n");
    differential::compare_messages("print({1}.difference([[1]]))\n");
    differential::compare_messages("print({1}.symmetric_difference([[1]]))\n");
    differential::compare_messages("s = {1}\ns.difference_update([[1]])\n");
    differential::compare_messages("s = {1}\ns.symmetric_difference_update([[1]])\n");
    differential::compare_messages("s = {1}\ns.intersection_update([[1]])\n");
    differential::compare_messages("s = {frozenset({1})}\ns.remove(frozenset({2}))\n");
}

#[test]
fn set_methods_take_every_kind_of_operand() {
    // A set needle matches the equal frozenset.
    assert_unordered_translation!(indoc! {"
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
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(1 | 2)
        for c in set('abc'):
            print(c)
    "}), @"
    input.py:1:7: error[unsupported-operation] `|` between `Literal[1]` and `Literal[2]` is not supported
    input.py:2:14: error[unsupported-operation] iterating over a `str` is not supported yet
    ");
}

#[test]
fn sets_in_comprehensions_and_conditional_expressions() {
    assert_unordered_translation!(indoc! {"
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
