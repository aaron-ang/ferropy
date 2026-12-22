use indoc::indoc;

use crate::differential::{self, assert_translation, assert_unordered_translation};
use crate::support::Program;

#[test]
fn list_comprehensions() {
    assert_translation!(indoc! {"
        def squares(n: int) -> list[int]:
            return [i * i for i in range(n)]


        def evens(xs: list[int]) -> list[int]:
            return [x for x in xs if x % 2 == 0 if x > 2]


        def pairs(xs: list[int], ys: tuple[str, ...]) -> list[tuple[int, str]]:
            return [(x, y) for x in xs if x != 2 for y in ys]


        def sums(points: list[tuple[int, int]]) -> list[int]:
            return [a + b for a, b in points]


        def grid(n: int) -> list[list[int]]:
            return [[row * n + col for col in range(n)] for row in range(n)]


        print(squares(5), squares(0))
        print(evens([1, 2, 3, 4, 5, 6, 8]))
        print(pairs([1, 2, 3], ('a', 'b')))
        print(sums([(1, 2), (3, 4)]))
        print(grid(3))
        names = {'x': 1, 'y': 2}
        print([k for k in names], [v * 10 for v in names.values()])
        print([f'{k}={v}' for k, v in names.items()])
        print([x / 2 for x in [1, 2, 3]], [[] for _ in range(2)])
    "});
}

#[test]
fn dict_comprehensions() {
    assert_translation!(indoc! {"
        def index(words: list[str]) -> dict[str, int]:
            return {word: len(word) for word in words if word}


        def invert(d: dict[str, int]) -> dict[int, str]:
            return {v: k for k, v in d.items()}


        print(index(['a', 'bb', '', 'ccc', 'bb']))
        print(invert({'one': 1, 'uno': 1, 'two': 2}))
        print({i: [j for j in range(i)] for i in range(3)})
        print({(i, j): i * j for i in range(2) for j in range(2)})
        print({1: 'int', 1.0: 'float', True: 'bool'}, {k: str(k) for k in [1, 1.0, True]})
    "});
}

#[test]
fn set_comprehensions() {
    assert_unordered_translation!(indoc! {"
        def residues(xs: list[int], n: int) -> set[int]:
            return {x % n for x in xs if x > 0}


        def pairs(n: int) -> set[tuple[int, int]]:
            return {(a, b) for a in range(n) for b in range(a)}


        print(residues([3, 5, 7, 9, -1, 11], 4), residues([], 3))
        print(pairs(3), len(pairs(10)))
        print({x for x in [1, 1.0, True, 2]}, {s for s in ['a', 'b', 'a']})
        print({frozenset({i}) for i in range(1)}, [{i for i in range(j)} for j in range(2)])
        print({i: {j for j in range(i)} for i in range(1, 2)}, {x for x in {3, 3}} == {3})
        print(3 in {z for z in range(4)}, {1, 2}.issubset({z for z in range(4)}))
        print(frozenset({z for z in range(2)}) == frozenset({0, 1}), set({z for z in range(1)}))
        print({1 for _ in range(2)} if len(pairs(2)) else {2 for _ in range(1)})
    "});
}

#[test]
fn comprehension_scopes() {
    assert_translation!(indoc! {"
        x = [1, 2, 3]
        y = 10
        print([x for x in x], x)
        print([[x + y for y in range(2)] for x in x], y)
        print([y for x in x for y in range(x)], y)


        def shadow(x: int) -> list[int]:
            values = [x * 2 for x in range(x)]
            values.append(x)
            return values


        print(shadow(3))
        pairs = [(1, 'a'), (2, 'b')]
        print([[c for _, c in pairs] for _, c in pairs])
    "});
}

#[test]
fn comprehensions_in_modules() {
    assert_translation!(Program::fixture("comprehension_modules", "input.py"));
}

#[test]
fn comprehension_effects() {
    assert_translation!(indoc! {"
        def show(label: str, value: int) -> int:
            print(label, value)
            return value


        def items() -> list[int]:
            print('items')
            return [1, 2]


        print([show('element', x) for x in items() if show('test', x) > 1])
        print({show('key', x): show('value', -x) for x in items()})
        print({show('element', x) for x in items() if show('test', x) > 1})
        print([show('inner', y) for x in items() for y in [show('iterable', x)]])
        xs = [1, 2]
        print([xs.append(x) for x in xs if len(xs) < 5], xs)
    "});
}

#[test]
fn comprehension_errors() {
    differential::compare_program_message(
        indoc! {"
            d = {'a': 1}
            print({k: d[k] for k in ['a', 'b']})
        "},
        "KeyError: 'b'",
    );
    differential::compare_program_message(
        indoc! {"
            d = {'a': 1}
            print({d[k] for k in ['a', 'b']})
        "},
        "KeyError: 'b'",
    );
    differential::compare_program_message(
        indoc! {"
            d = {'a': 1}
            print(set(d[k] for k in ['a', 'b']))
        "},
        "KeyError: 'b'",
    );
    differential::compare_program_message(
        indoc! {"
            def key(k: str) -> str:
                print(k)
                return k


            d = {'a': 1, 'c': 3}
            s: set[int] = set()
            s.update(d[key(k)] for k in ['a', 'b', 'c'])
        "},
        "KeyError: 'b'",
    );
    differential::compare_program_message(
        indoc! {"
            xs = [1, 2]
            print([xs[x] for x in range(3)])
        "},
        "IndexError: list index out of range",
    );
}

#[test]
fn generator_expressions_in_for_loops() {
    assert_translation!(indoc! {"
        def show(label: str, value: int) -> int:
            print(label, value)
            return value


        for y in (show('yield', x) for x in range(4) if x != 1):
            print('body', y)
            if y == 2:
                continue
            if y == 3:
                break
            print('after', y)

        total = 0
        for a, b in ((x, x * x) for x in [1, 2, 3]):
            for c in (b - z for z in range(a)):
                total += c
        print(total)

        n = 1
        for v in (x + n for x in range(3)):
            n = 10
            print(v)
        empty: dict[str, int] = {}
        for w in (k for k in empty):
            print(w)
        for i in (i * j for i in range(3) for j in range(3) if i):
            if i > 3:
                break
            print(i)
        for i in (j for j in range(2)):
            if i:
                break
            print(i)
        for name in (s + '!' for s in ['a', 'b']):
            while True:
                break
            print(name)
    "});
}

#[test]
fn generator_expressions_in_calls_and_comprehensions() {
    assert_unordered_translation!(indoc! {"
        def squares(n: int) -> set[int]:
            return set(i * i for i in range(n) if i != 2)


        def grid(xs: list[int], n: int) -> frozenset[tuple[int, int]]:
            return frozenset((x, y) for x in xs if x > 0 for y in range(x) if y < n)


        print(squares(5), grid([2, -1, 3], 2))
        s: set[int] = {1, 2}
        s.update(x + 10 for x in s.copy())
        print(s, s.union(y for y in [7, 7]), s.isdisjoint(z for z in range(3)))
        print([w * 2 for w in (v + 1 for v in [1, 2, 3]) if w != 3])
        print(set(frozenset(b for b in range(a)) for a in range(3)))
        print([set(q for q in range(p)) for p in range(3)])
    "});
}

#[test]
fn generator_expressions_stay_lazy() {
    assert_translation!(indoc! {"
        def show(label: str, value: int) -> int:
            print(label, value)
            return value


        def items() -> list[int]:
            print('items')
            return [1, 2, 3]


        print({0}.issubset(show('element', x) for x in items()))
        print({2}.isdisjoint(show('x', x) for x in items() if show('test', x) > 0))
        print(set(show('inner', y) for x in items() if x < 2 for y in [show('iterable', x)]))
        xs = [1, 2]
        print(len(set(xs.append(x) for x in xs if len(xs) < 5)), xs)
        k = 1
        for y in (w for w in (show('z', z * k) for z in items())):
            print('body', y)
            j = k + 1
    "});
}

#[test]
fn rejects_unsupported_comprehensions() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        g = (x for x in range(3))
        print(sum(x for x in range(3)))
        print([x for x in (y for y in range(3))])
        k = 1
        for y in (w for w in (z * k for z in range(3))):
            k = 10
        n = 0
        for n in (v for u in range(2) for v in (u + n for _ in range(1))):
            pass
    "}), @"
    input.py:1:5: error[unsupported-syntax] generator expression outside a `for` statement, a comprehension, `set()`, `frozenset()` or a set method is not supported yet
    input.py:2:11: error[unsupported-syntax] generator expression outside a `for` statement, a comprehension, `set()`, `frozenset()` or a set method is not supported yet
    input.py:5:22: error[unsupported-syntax] generator expression in a `for` statement's generator that reads a variable the loop assigns is not supported yet
    input.py:8:40: error[unsupported-syntax] generator expression in a `for` statement's generator that reads a variable the loop assigns is not supported yet
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(set((a for a in range(2)), (b for b in range(2))))
    "}), @"input.py:1:7: error[no-matching-overload] No overload of `set.__init__` matches arguments");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print([c for c in 'abc'])
    "}), @"input.py:1:19: error[unsupported-operation] iterating over a `str` is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(items: list[list[int]], mixed: list[int | list[int]]) -> None:
            print({x for x in items})
            print([{y for y in mixed} for _ in range(2)])
    "}), @"
    input.py:2:12: error[unhashable-type] `x` has type list[int], which is not provably hashable
    input.py:3:13: error[unhashable-type] `y` has type int | list[int], which is not provably hashable
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print([y for x in range(2) for y in [z] for z in range(2)])
    "}), @"
    input.py:1:8: error[dynamic-type] `y` has type Unknown
    input.py:1:32: error[dynamic-type] `y` has type Unknown
    input.py:1:38: error[unresolved-reference] Name `z` used when not defined
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        async def f(xs: list[int]) -> list[int]:
            return [x async for x in xs]
    "}), @"
    input.py:1:11: error[unsupported-syntax] `async` function is not supported
    input.py:2:12: error[unsupported-syntax] asynchronous comprehension is not supported
    input.py:2:30: error[not-iterable] Object of type `list[int]` is not async-iterable
    ");
}
