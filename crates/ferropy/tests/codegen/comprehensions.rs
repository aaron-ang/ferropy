use indoc::indoc;

use crate::differential::{self, assert_translation};
use crate::support::Program;

#[test]
fn list_comprehensions() {
    differential::compare(indoc! {"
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
    differential::compare(indoc! {"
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
    differential::compare_unordered(indoc! {"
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
    differential::compare(indoc! {"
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
    differential::compare(Program::fixture("comprehension_modules", "input.py"));
}

#[test]
fn comprehension_effects() {
    differential::compare(indoc! {"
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
    differential::compare_unordered(indoc! {"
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
    differential::compare(indoc! {"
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
        print((x for x in range(3)))
        print(sum(x for x in range(3)))
        print([x for x in (y for y in range(3))])
        k = 1
        for y in (w for w in (z * k for z in range(3))):
            k = 10
        n = 0
        for n in (v for u in range(2) for v in (u + n for _ in range(1))):
            pass
    "}), @"
    input.py:1:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:2:11: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:5:22: error[unsupported-syntax] generator expression in a `for` statement's generator that reads a variable the loop assigns is not supported yet
    input.py:8:40: error[unsupported-syntax] generator expression in a `for` statement's generator that reads a variable the loop assigns is not supported yet
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(set((a for a in range(2)), (b for b in range(2))))
    "}), @"input.py:1:7: error[no-matching-overload] No overload of `set.__init__` matches arguments");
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

#[test]
fn stored_generators() {
    differential::compare_messages(indoc! {"
        from collections.abc import Generator, Iterator


        def show(label: str, value: int) -> int:
            print(label, value)
            return value


        def items(label: str) -> list[int]:
            print(label)
            return [3, 1, 2]


        def scaled(xs: list[int]) -> Iterator[int]:
            return (x * factor for x in xs)


        def total(values: Iterator[int]) -> int:
            n = 0
            for value in values:
                n += value
            return n


        def evens(xs: list[int], limit: int) -> Generator[int, None, None]:
            half = limit // 2
            found = (x for x in xs if x % 2 == 0 and x < limit + half)
            return found


        g = (show('element', x) for x in items('first'))
        print('created')
        for v in g:
            print('body', v)
            break
        alias = g
        print(sorted(alias), sorted(g))
        xs = [1, 2, 3]
        h = (x + 1 for x in xs)
        xs.append(4)
        print([y for y in h], {y for y in h})
        factor = 2
        s = scaled(xs)
        factor = 3
        print(total(s), total(values=scaled(xs)), total(s))
        e = evens(xs, 4)
        print(min(e), max(e, default=-1), 4 in frozenset(evens(xs, 9)))
        pairs = ((a, b) for a in range(2) for b in (show('inner', a), a + 10))
        nested = (b * 2 for a, b in pairs if a < 1)
        print(sorted(nested))
        seen: set[int] = set()
        seen.update(x for x in xs)
        seen.update(evens(xs, 9))
        print(len(seen), 4 in seen, 5 in seen)
    "});
}

#[test]
fn generators_that_advance_themselves() {
    differential::compare_messages(indoc! {"
        def again() -> int:
            for v in g:
                return v
            return -1


        g = (again() for _ in range(2))
        for v in g:
            print(v)
    "});
}

#[test]
fn stored_generators_finish_at_errors() {
    differential::compare_messages(indoc! {"
        from collections.abc import Iterator


        def quotients(xs: list[int]) -> Iterator[int]:
            return (10 // x for x in xs)


        g = quotients([5, 0, 2])
        for v in g:
            print(v)
    "});
}

#[test]
fn stored_generators_of_other_modules() {
    differential::compare_messages(Program::from([
        (
            "input.py",
            "import numbers_\nfor v in numbers_.g:\n    print(v)\n",
        ),
        ("numbers_.py", "g = (x * 2 for x in range(3))\n"),
    ]));
}

#[test]
fn rejects_misused_stored_generators() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        g = (x for x in range(3))
        print(g)
        print(g == g, [g])
        a, b, c = g
        h = k = (x for x in range(3))
    "}), @"
    input.py:2:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:3:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:3:12: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:3:15: error[unsupported-type] `[g]` has type list[GeneratorType[int, None, None]]
    input.py:3:16: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:4:11: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:5:1: error[unsupported-syntax] chained assignment is not supported
    input.py:5:9: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def later(xs: list[int]) -> None:
            n = 1
            g = (x + n for x in xs)
            n = 2
            print(sorted(g))


        def looped(xs: list[int]) -> None:
            for n in range(2):
                g = (x + n for x in xs)
                print(sorted(g))


        def deleted(xs: list[int], n: int) -> None:
            g = (x + n for x in xs)
            del n
            print(sorted(g))


        def inner(xs: list[int]) -> None:
            m = 1
            g = (y for y in (x + m for x in xs))
            m = 2
            print(sorted(g))


        k = 1
        top = (x + k for x in range(3))
        k = 2
        print(sorted(top))
    "}), @"
    input.py:3:14: error[unsupported-syntax] generator expression that reads `n`, which `later` rebinds is not supported yet
    input.py:10:18: error[unsupported-syntax] generator expression that reads `n`, which `looped` binds in a block or after the generator is not supported yet
    input.py:15:14: error[unsupported-syntax] generator expression that reads `n`, which `deleted` deletes is not supported yet
    input.py:22:26: error[unsupported-syntax] generator expression that reads `m`, which `inner` rebinds is not supported yet
    input.py:28:12: error[unsupported-syntax] generator expression that reads `k`, which `__main__` rebinds is not supported yet
    ");
}

#[test]
fn rejects_generators_beside_unsupported_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterable, Iterator


        def maybe(flag: bool) -> Iterator[int] | None:
            return (x for x in range(3)) if flag else None


        def total(values: Iterable[int]) -> int:
            n = 0
            for value in values:
                n += value
            return n


        print(total(x for x in range(3)))
    "}), @"
    input.py:4:26: error[unsupported-type] `Iterator[int] | None` has type Iterator[int] | None
    input.py:5:12: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    input.py:5:12: error[unsupported-type] `(x for x in range(3)) if flag else None` has type GeneratorType[int, None, None] | None
    input.py:8:19: error[unsupported-type] `Iterable[int]` has type Iterable[int]
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterator


        def mapped(fn: Callable[[int], int], xs: list[int]) -> Iterator[int]:
            return (fn(x) for x in xs)


        def wrapped(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            def wrap(x: int) -> int:
                return fn(x)
            g = (wrap(x) for x in xs)
            return sorted(g)


        def nested(gs: list[Iterator[int]]) -> None:
            for g in gs:
                print(sorted(g))


        def later(xs: list[int]) -> None:
            g = None
            print(g)
            g = (x for x in xs)
            print(sorted(g))


        h = (x for x in range(3))
        print(sorted(h))
        h = 1
    "}), @"
    input.py:5:12: error[unsupported-syntax] generator expression stored in a function with `Callable` parameter `fn` is not supported yet
    input.py:11:9: error[unsupported-syntax] generator expression stored in a function with `Callable` parameter `fn` is not supported yet
    input.py:15:16: error[unsupported-type] `list[Iterator[int]]` has type list[Iterator[int]]
    input.py:23:5: error[unsupported-syntax] variable `g` that holds a generator and another value is not supported
    input.py:27:1: error[unsupported-syntax] variable `h` that holds a generator and another value is not supported
    ");
    insta::assert_snapshot!(differential::rejected(Program::from([
        ("input.py", "import numbers_\nprint(numbers_.g)\n"),
        ("numbers_.py", "g = (x * 2 for x in range(3))\n"),
    ])), @"input.py:2:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet");
}
