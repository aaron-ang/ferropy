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
    differential::compare_error(indoc! {"
            d = {'a': 1}
            print({k: d[k] for k in ['a', 'b']})
        "});
    differential::compare_error(indoc! {"
            d = {'a': 1}
            print({d[k] for k in ['a', 'b']})
        "});
    differential::compare_error(indoc! {"
            d = {'a': 1}
            print(set(d[k] for k in ['a', 'b']))
        "});
    differential::compare_error(indoc! {"
            def key(k: str) -> str:
                print(k)
                return k


            d = {'a': 1, 'c': 3}
            s: set[int] = set()
            s.update(d[key(k)] for k in ['a', 'b', 'c'])
        "});
    differential::compare_error(indoc! {"
            xs = [1, 2]
            print([xs[x] for x in range(3)])
        "});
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
        print(x for x in range(3))
        print([x for x in (y for y in range(3))])
        k = 1
        for y in (w for w in (z * k for z in range(3))):
            k = 10
        n = 0
        for n in (v for u in range(2) for v in (u + n for _ in range(1))):
            pass
    "}), @"
    input.py:1:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:2:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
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
    input.py:2:30: error[not-iterable] Object of type `list[int]` is not async-iterable
    input.py:2:30: error[unsupported-syntax] `async for` over anything but an `AsyncIterator` or an object with an `__aiter__` is not supported yet
    ");
}

#[test]
fn stored_generators() {
    differential::compare(indoc! {"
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
fn stored_generators_keep_what_they_read() {
    differential::compare(indoc! {"
        from collections.abc import Iterable, Iterator


        def closing(name: str) -> Iterator[int]:
            try:
                yield 1
                yield 2
            finally:
                print('closed', name)


        def first(items: Iterator[int]) -> int:
            for n in items:
                return n
            return -1


        def total(items: Iterable[int]) -> int:
            result = 0
            for n in items:
                result += n
            return result


        def partial() -> None:
            inner = closing('inner')
            g = (x * 2 for x in inner)
            print(first(g))
            del inner
            print('open')
            del g
            print('deleted')
            pairs = (x + y for x in closing('pairs') for y in [10, 20])
            print(first(pairs), first(pairs), first(pairs))


        def described(xs: list[int]) -> None:
            try:
                raise ValueError('bad')
            except ValueError as e:
                g = (str(e) + str(x) for x in xs)
                print([s for s in g])


        def totals(rows: list[list[int]]) -> Iterator[int]:
            return (total(x + len(row) for x in row) for row in rows)


        partial()
        described([1, 2])
        print([n for n in totals([[1, 2], [], [3]])])
        print([total(x + len(row) for x in row) for row in [[1, 2], [3]]])
    "});
}

#[test]
fn generators_that_advance_themselves() {
    differential::compare_error(indoc! {"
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
    differential::compare_error(indoc! {"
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
    differential::compare(Program::from([
        (
            "input.py",
            "import numbers_\nfor v in numbers_.g:\n    print(v)\n",
        ),
        ("numbers_.py", "g = (x * 2 for x in range(3))\n"),
    ]));
}

// A `Callable` parameter borrows its function only for the call, so a
// stored generator may sit beside it as long as it never reads it.
#[test]
fn stored_generators_beside_callable_parameters() {
    differential::compare(indoc! {"
        from collections.abc import Callable, Iterator


        def applied(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            g = (x * 2 for x in xs)
            return [fn(y) for y in g]


        def doubled(fn: Callable[[int], int], xs: list[int]) -> Iterator[int]:
            def double(x: int) -> int:
                return x * 2

            first = fn(1)
            return (double(x) + first for x in xs)


        def keyed(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            g = (max([x, -x], key=lambda y: y % 3) for x in xs)
            return sorted(g, key=fn)


        def eager(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            g = (y + 1 for y in [fn(x) for x in xs])
            return sorted(g)


        def inner(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            def shifted(ys: list[int]) -> list[int]:
                g = (y + 1 for y in [fn(y) for y in ys])
                return sorted(g)

            return shifted(xs)


        def shadowed(fn: Callable[[int], int], xs: list[int]) -> list[int]:
            def offset(ys: list[int]) -> list[int]:
                fn = 5
                g = (fn + y for y in ys)
                return sorted(g)

            return offset([fn(x) for x in xs])


        def main() -> None:
            print(applied(lambda v: v + 1, [1, 2]))
            for v in doubled(lambda v: v * 10, [3, 4]):
                print(v)
            print(keyed(lambda v: -v, [5, 6]))
            print(eager(lambda v: v * v, [3, 1, 2]))
            print(inner(lambda v: v - 1, [4, 2]))
            print(shadowed(lambda v: v * 3, [2, 1]))


        main()
    "});
}

// A stored generator reads each variable of its scope when a step runs,
// after the scope may have bound it again or deleted it.
#[test]
fn stored_generators_read_current_values_through_inner_generators() {
    differential::compare(indoc! {"
        def mapped() -> list[int]:
            n = 1
            g = (y for y in (x + n for x in range(3)))
            n = 10
            return sorted(g)


        def filtered() -> list[int]:
            m = 1
            g = (y * 2 for y in (x for x in range(4) if x > m))
            m = 2
            return sorted(g)


        print(mapped(), filtered())
        n = 1
        top = (y for y in (x + n for x in range(3)))
        n = 10
        print(sorted(top))
    "});
}

#[test]
fn stored_generators_read_current_values() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def show(g: Iterator[int]) -> None:
            for v in g:
                print(v)


        def first(g: Iterator[int]) -> int:
            for v in g:
                return v
            return 0


        def rebound() -> Iterator[int]:
            n = 1
            g = (n * x for x in [1, 2])
            n = 10
            return g


        def looped() -> None:
            for i in range(3):
                g = (i * x for x in [1, 2])
                if i == 1:
                    i = 7
                show(g)


        def suspended() -> None:
            k = 1
            g = (k * x for x in [1, 2, 3])
            for v in g:
                print(v)
                k += 10


        def called_back() -> None:
            c = 1
            g = (c * x for x in [1, 2, 3])
            c = first(g) + 5
            show(g)


        def parameter(n: int, s: str) -> Iterator[str]:
            g = (s * (n + x) for x in [0, 1] if n > 0)
            n = 2
            s = s + '!'
            s += '?'
            return g


        def nested(rows: list[int]) -> Iterator[int]:
            step = 1
            g = (r + c * step for r in rows for c in range(step + 1))
            step = 2
            return g


        show(rebound())
        looped()
        suspended()
        called_back()
        for t in parameter(1, 'ab'):
            print(t)
        show(nested([10, 20]))
        n = 1
        top = (n * x for x in [1, 2])
        n = 10
        show(top)
        for i in range(2):
            h = (i + x for x in [10])
            i = i + 100
            show(h)
    "});
}

// Variables bound on some paths, by unpacking or in loops.
#[test]
fn stored_generators_read_variables_bound_in_blocks() {
    differential::compare(indoc! {"
        from collections.abc import Iterator


        def show(g: Iterator[int]) -> None:
            for v in g:
                print(v)


        def branch(flag: bool) -> Iterator[int]:
            if flag:
                n = 1
            else:
                n = 2
            g = (n * x for x in [1, 2])
            if flag:
                n = 30
            return g


        def unpacked() -> Iterator[int]:
            a, b = 1, 2
            g = (a + b + x for x in [0])
            a, b = 10, 20
            return g


        def counted() -> Iterator[int]:
            total = 0
            g = (total + x for x in [0, 1])
            for k in range(4):
                total += k
            return g


        def maybe(flag: bool) -> Iterator[str]:
            label: str | None = None
            if flag:
                label = 'on'
            g = (str(label) + c for c in 'ab')
            label = None if flag else 'off'
            if label is None:
                print('none')
            print(label in ['off'])
            return g


        show(branch(True))
        show(branch(False))
        show(unpacked())
        show(counted())
        for t in maybe(True):
            print(t)
        for t in maybe(False):
            print(t)
    "});
}

// A step that reads a variable its scope deleted raises the error for the
// scope: a function's free variable or a module's global.
#[test]
fn stored_generators_read_deleted_variables() {
    differential::compare_error(indoc! {"
        from collections.abc import Iterator


        def show(g: Iterator[int]) -> None:
            for v in g:
                print(v)


        def deleted() -> Iterator[int]:
            vanished = 1
            g = (vanished + x for x in [1, 2])
            del vanished
            return g


        def parameter(dropped: int) -> Iterator[int]:
            g = (dropped + x for x in [1, 2])
            del dropped
            return g


        for v in parameter(5):
            print(v)
        show(deleted())
    "});
    differential::compare_error(indoc! {"
        removed = 1
        g = (removed + x for x in [1, 2])
        del removed
        for v in g:
            print(v)
    "});
    differential::compare_error(indoc! {"
        def never() -> bool:
            return False


        if never():
            missing = 1
        g = (missing + x for x in [1, 2])
        for v in g:
            print(v)
    "});
}

#[test]
fn rejects_misused_stored_generators() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        g = (x for x in range(3))
        print(g)
        print(g == g, [g])
        h = k = (x for x in range(3))
    "}), @"
    input.py:2:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:3:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:3:12: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:3:15: error[unsupported-type] `[g]` has type list[GeneratorType[int, None, None]]
    input.py:3:16: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:4:9: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator


        def optional() -> Iterator[str | None]:
            value: str | None = 'hello'
            items = (value for _ in range(1))
            value = None
            return items


        def widened() -> Iterator[float]:
            m = 1
            g = (m * 2 for _ in range(1))
            m = 2.5
            return g


        def decided() -> Iterator[int]:
            n = 1
            g = (10 if n == 1 else 20 for _ in range(1))
            n = 2
            return g


        def indexed() -> Iterator[str]:
            t = (1, 'a')
            i = 1
            g = (str(t[i]) for _ in range(1))
            i = 0
            return g


        def reshaped() -> Iterator[str]:
            t = (1, 'a')
            g = (str(t[1]) for _ in range(1))
            t = (1, 2)
            return g


        k = 1
        top = (x + k for x in range(3))
        k = 'two'
    "}), @"
    input.py:6:14: error[unsupported-syntax] generator expression that reads `value`, which may hold another type when the generator runs is not supported yet
    input.py:13:10: error[unsupported-syntax] generator expression that reads `m`, which may hold another type when the generator runs is not supported yet
    input.py:20:16: error[unsupported-syntax] generator expression that reads `n`, which may hold another type when the generator runs is not supported yet
    input.py:28:16: error[unsupported-syntax] generator expression that reads `i`, which may hold another type when the generator runs is not supported yet
    input.py:35:14: error[unsupported-syntax] generator expression that reads `t`, which may hold another type when the generator runs is not supported yet
    input.py:41:12: error[unsupported-syntax] generator expression that reads `k`, which may hold another type when the generator runs is not supported yet
    ");
}

#[test]
fn rejects_generators_beside_unsupported_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator


        def maybe(flag: bool) -> Iterator[int] | None:
            return (x for x in range(3)) if flag else None
    "}), @"
    input.py:4:26: error[unsupported-type] `Iterator[int] | None` has type Iterator[int] | None
    input.py:5:12: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet
    input.py:5:12: error[unsupported-type] `(x for x in range(3)) if flag else None` has type GeneratorType[int, None, None] | None
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator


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
    input.py:4:16: error[unsupported-type] `list[Iterator[int]]` has type list[Iterator[int]]
    input.py:12:5: error[unsupported-syntax] variable `g` that holds a generator and another value is not supported
    input.py:16:1: error[unsupported-syntax] variable `h` that holds a generator and another value is not supported
    ");
    insta::assert_snapshot!(differential::rejected(Program::from([
        ("input.py", "import numbers_\nprint(numbers_.g)\n"),
        ("numbers_.py", "g = (x * 2 for x in range(3))\n"),
    ])), @"input.py:2:7: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, an unpacking, a `return`, a `yield from`, an argument of the program's own function, or the iterable that a builtin or a set method takes is not supported yet");
}

#[test]
fn stored_generators_call_functions_and_raise() {
    differential::compare(include_str!("../fixtures/generator_captures.py"));
}

#[test]
fn rejects_consumed_generators_that_read_what_a_later_argument_assigns() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        import math


        def calls() -> None:
            x = 1
            print(math.dist((x for _ in range(1)), [x := 3]))
            print(math.prod((x for _ in range(2)), start=(x := 3)))
            print(sum((y for y in (x for _ in range(2))), (x := 3)))
            print(max((x for _ in range(2)), key=abs, default=(x := 3)))
            print(sorted((x for _ in range(2)), reverse=bool(x := 0)))
            print({0}.union((x for _ in range(2)), [x := 5]))
            print(dict(((str(x), x) for _ in range(2)), a=(x := 3)))
            print(sum((x for _ in range(2)), len([x := v for v in [4]])))


        calls()
        top = 1
        print(sum((top for _ in range(2)), (top := 3)))
    "}), @"
    input.py:6:22: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:7:22: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:8:28: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:9:16: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:10:19: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:11:22: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:12:22: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:13:16: error[unsupported-syntax] generator expression that reads `x`, which a later argument assigns is not supported yet
    input.py:18:12: error[unsupported-syntax] generator expression that reads `top`, which a later argument assigns is not supported yet
    ");
}

#[test]
fn generators_read_what_other_arguments_assign() {
    differential::compare(indoc! {"
        def calls() -> None:
            x = 1
            print(sum((y for y in [x, x]), (x := 3)))
            print(sum([x for _ in range(2)], (x := 4)))
            print(sum(map(abs, (x for _ in range(2))), (x := 5)))
            print(list(zip((x for _ in range(2)), [x := 6, 0])))
            print(max((x := 7), sum(x for _ in range(2))))


        def rebound() -> None:
            x = 1

            def assign() -> int:
                nonlocal x
                x = 3
                return 0

            print(sum((x for _ in range(2)), assign()))


        calls()
        rebound()
    "});
}
