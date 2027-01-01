use indoc::indoc;

use crate::differential;

#[test]
fn chained_assignment() {
    differential::compare(indoc! {r#"
        def noisy(n: int) -> int:
            print("noisy", n)
            return n

        a = b = noisy(1)
        a += 1
        print(a, b)

        # Every target holds the same object.
        first = second = [1]
        first.append(2)
        print(first, second)

        # Targets bind left to right, after the value runs once.
        xs = [0, 0, 0]
        i = xs[i] = 2
        print(i, xs)
        xs[noisy(0)] = xs[noisy(1)] = noisy(5)
        print(xs)
        x, y = z = noisy(3), noisy(4)
        print(x, y, z)
        p = q, r = [7, 8]
        print(p, q, r)
        (s, t), u = v = (("s", "t"), "u")
        print(s, t, u, v)
        x = y = x + y
        print(x, y)

        def local(words: list[str]) -> int:
            size = total = len(words)
            last = words[0] = "end"
            for word in words:
                total = size = total + len(word)
            print(last, words)
            return size + total

        print(local(["a", "bc"]))
        d: dict[str, int] = {}
        d["k"] = d["l"] = n = noisy(9)
        print(d, n)
    "#});
}

#[test]
fn chained_assignment_order() {
    differential::compare_error(indoc! {"
        xs = [1]
        ys = [1, 2]
        try_first = xs[0] = 5
        print(try_first, xs)
        def fail() -> int:
            print('fail', xs)
            return 1 // 0
        xs[0] = ys[fail()] = 7
    "});
}

#[test]
fn annotations_and_inert_expressions() {
    differential::compare(indoc! {r#"
        count: int
        """A string literal that documents `count`."""
        ...

        def stub() -> None: ...

        def pick(b: bool) -> str:
            name: str
            ...
            if b:
                name = "yes"
            else:
                name = "no"
            total: float
            total = 1.5
            return name + str(total)

        def shadow(n: int) -> int:
            n: int
            return n

        print(stub(), pick(True), pick(False), shadow(3))
        count = 4
        print(count)
        for i in range(2):
            ...
    "#});
}

#[test]
fn rejects_unsupported_bindings() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        count: int
        print(count)
        value = ...
        print(...)
    "}), @"
    input.py:2:7: error[unresolved-reference] Name `count` used when not defined
    input.py:3:9: error[unsupported-syntax] `...` literal is not supported
    input.py:4:7: error[unsupported-syntax] `...` literal is not supported
    ");
}

#[test]
fn assignment_expressions() {
    differential::compare(indoc! {r#"
        def noisy(n: int) -> int:
            print("noisy", n)
            return n

        if (n := noisy(3)) > 2:
            print("big", n)
        print((m := noisy(1)) + m, m)
        x = 1
        print(x + (x := 2), x, (x := 5) + x)
        print(x, (x := 6), x)
        (y := noisy(8))
        print(y)

        words = ["a", "bb", "ccc"]
        while (size := len(words)) > 1:
            print(size, words.pop())
        print(size)

        def first_long(words: list[str], limit: int) -> str | None:
            index = 0
            while index < len(words) and (length := len(words[index])) < limit:
                print("skip", length)
                index += 1
            if index < len(words) and (word := words[index]) != "":
                return word
            return None

        print(first_long(["a", "bb", "cccc"], 3), first_long(["a"], 3))

        def shared() -> None:
            xs = [1]
            ys = (zs := xs)
            zs.append(2)
            print(xs, ys, zs)
            print([ws := [0], ws], [0 for _ in ws])
            ws.append(1)
            print(ws)

        shared()

        def paths(a: int, b: int) -> int:
            if not ((p := a) > 0 and (q := b) > 0):
                return p
            r = (s := q) if p > 1 else (s := p)
            if (t := r) < 0 or (u := t + 1) > 100:
                return t
            return p + q + r + s + t + u

        print(paths(0, 1), paths(1, 2), paths(3, 200), paths(2, 0))

        def texts(name: str) -> str:
            print(f"{(upper := name + '!')} {upper}")
            if upper and (joined := upper + upper):
                return joined
            return upper

        print(texts("a"))
        t = (k := 1, l := 2)
        print(t, k, l)
        d = {(key := "a"): (value := 1), key + "b": value + 1}
        print(d)
        print(1 < (c := noisy(2)) < 3, c)
    "#});
}

#[test]
fn assignment_expressions_rebind_deleted_names() {
    differential::compare(indoc! {"
        def branches(xs: list[int]) -> int:
            for x in xs:
                v = w = x
                del v, w
                if (v := x) > 1 and (w := x) > 2:
                    break
                elif (w := -x) < -1:
                    break
            else:
                v = w = 0
            return v * 10 + w

        print(branches([1, 2]), branches([1, 3]), branches([1]))

        def loops(xs: list[int]) -> int:
            for x in xs:
                n = m = x
                del n, m
                while (n := x) > 5:
                    x -= 1
                for _ in range(m := x):
                    pass
                if n + m > 5:
                    break
            else:
                n = m = 0
            return n * 10 + m

        print(loops([1, 9]), loops([1]))
    "});
}

#[test]
fn assignment_expressions_around_exceptions() {
    differential::compare(indoc! {r#"
        def divide(xs: list[int], stop: int) -> str:
            log = ""
            while len(xs) > 0 and (x := xs.pop()) != stop:
                try:
                    if (y := 12 // x) > 3:
                        z = (w := y) + 1
                    else:
                        z = (w := x)
                except ZeroDivisionError:
                    log += "zero "
                    continue
                finally:
                    log += f"x{x} " if (even := x % 2 == 0) else "odd "
                log += f"{y} {z} {w} {even} "
            else:
                return log + "end"
            return log

        print(divide([1, 0, 4, 3], 9), divide([5, 6, 2], 6))
    "#});
}

#[test]
fn assignment_expressions_in_comprehensions() {
    differential::compare(indoc! {r#"
        def halves(xs: list[int]) -> list[int]:
            last = 0
            found = [half for x in xs if (half := x // 2) > 0]
            total = [last := last + x for x in xs]
            print(last, total)
            return found

        print(halves([1, 2, 5]))

        def seen(words: list[str]) -> str:
            longest = ""
            sizes = {word: len(longest := word) for word in words if len(word) > len(longest)}
            print(sizes)
            return longest

        print(seen(["a", "abc", "b"]))
        total = 0
        partial = [total := total + n for n in range(5)]
        print(partial, total)
        last = inner = 0
        unique = {(last := n % 3) for n in range(5)}
        print(len(unique), last)
        nested = [[(inner := i * j) for j in range(3)] for i in range(3)]
        print(nested, inner)
    "#});
}

#[test]
fn assignment_expressions_in_captured_names() {
    differential::compare(indoc! {"
        def outer() -> int:
            total = 1

            def show() -> int:
                return total

            print(show())
            if (total := 5) > 2:
                print(show())
            return show()

        print(outer())
        level = 1

        def read() -> int:
            return level

        print(read(), (level := 2), read())
    "});
}

#[test]
fn assignment_expressions_in_lambdas() {
    differential::compare(indoc! {"
        from typing import Callable

        # Inlined lambdas (key, map, Callable parameter)
        print(sorted([3, 1, 2], key=lambda n: (m := n * 2) - m // 3))
        print(list(map(lambda n: (m := n + 1) * m, [1, 2, 3])))

        def apply(fn: Callable[[int], int], x: int) -> int:
            return fn(x)

        print(apply(lambda n: (k := n + 2) + k, 5))

        # Stored lambdas & scoping (does not leak to enclosing module scope)
        y = 100
        inc: Callable[[int], int] = lambda x: (y := x + 1) + y
        print(inc(5), inc(10), y)

        # Scoping inside a function (does not leak or overwrite outer local / global)
        g = 50
        def scoped(a: int) -> tuple[int, int, int]:
            global g
            y = 10
            f: Callable[[int], int] = lambda x: (y := x * 2) + (g := y + 1) + y + g
            return (f(a), y, g)

        print(scoped(3), g)

        # Rebinding a lambda parameter, including reading before rebinding & widening
        rebind_int: Callable[[int], int] = lambda x: (x := x + 1) + x
        print(rebind_int(4))
        rebind_str: Callable[[str], tuple[str, str]] = lambda s: (s, s := s + '!')
        print(rebind_str('hi'))
        widen_param: Callable[[int], int | str] = lambda x: (x := 'pos') if x > 0 else x
        print(widen_param(1), widen_param(0))

        # Conditional binding & widening of a walrus local inside a lambda
        abs_double: Callable[[int], int] = lambda x: ((v := x) if x > 0 else (v := -x)) + v
        print(abs_double(-4), abs_double(3))
        widen_local: Callable[[int], int | str] = lambda x: (v := 1) if x > 0 else (v := 'zero')
        print(widen_local(1), widen_local(0))

        # Nested lambdas (outer walrus captured by inner lambda, inner walrus local to inner)
        nested: Callable[[int], tuple[int, int]] = lambda x: (
            (a := x + 1),
            apply(lambda z: (b := z + a) + b, a),
        )
        print(nested(3))

        # Comprehension inside lambda (PEP 572: binds in lambda's scope, not enclosing scope)
        last = -1
        comp_in_lambda: Callable[[list[int]], tuple[int, list[int], int]] = (
            lambda xs: (last := 0, [last := x * 2 for x in xs], last)
        )
        print(comp_in_lambda([1, 2, 3]), comp_in_lambda([]), last)

        # Lambda inside comprehension (lambda walrus shadows comprehension variable)
        print([apply(lambda y: (x := y * 2) + x, x) for x in [1, 2, 3]])

        # Default expression evaluates in enclosing scope
        with_default: Callable[[int], int] = lambda x=(d := 7): x + d
        print(d, with_default(3))
    "});
}

#[test]
fn rejects_unsupported_assignment_expressions() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(sorted((last := n) for n in range(3)))
        def maybe(a: bool) -> int:
            if a and (n := 1) > 0:
                print(n)
            return n
        def skipped() -> int:
            print([(k := i) for i in range(0)])
            return k
        from typing import Callable
        bad_gen: Callable[[list[int]], int] = lambda xs: sum((t := x) for x in xs)
        bad_comp: Callable[[list[int]], tuple[list[int], int]] = lambda xs: ([u := x for x in xs], u)
        def bad_nested() -> int:
            outer: Callable[[], int] = lambda: ((c := 1), (inner := lambda: c), (c := 2), inner())[3]
            return outer()
    "}), @"
    input.py:1:15: error[unsupported-syntax] assignment expression in a generator expression is not supported
    input.py:5:12: error[possibly-unbound] reading `n` before every path assigns it is not supported
    input.py:8:12: error[possibly-unbound] reading `k` before every path assigns it is not supported
    input.py:10:55: error[unsupported-syntax] assignment expression in a generator expression is not supported
    input.py:11:92: error[possibly-unbound] reading `u` before every path assigns it is not supported
    input.py:13:69: error[unsupported-operation] a lambda that a variable or a container holds and that reads `c`, which may change before the lambda runs is not supported yet
    input.py:13:83: error[possibly-unbound] reading `inner` before every path assigns it is not supported
    ");
}

#[test]
fn stores_run_code_before_final_literals() {
    differential::compare_error(indoc! {"
        from typing import Final

        def index() -> int:
            return LIMIT

        xs = [0]
        first = xs[index()] = 1
        LIMIT: Final = 0
    "});
}

#[test]
fn deleted_loop_test_names() {
    differential::compare(indoc! {"
        def f(n: int) -> int:
            return n * 2

        i = 5
        while (x := f(i)) > 4:
            print(x)
            i -= 1
            del x
        print(x)
    "});
}

// A rejection in a header hides no names that the header binds before it.
#[test]
fn rejections_beside_assignment_expressions() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(n: int) -> int:
            return n

        xs = [1, 2]
        if (x := f(1)) > 0 and f(x) > 0 and xs.__sizeof__() > 0:
            print(x)
    "}), @"input.py:5:37: error[unsupported-operation] method `__sizeof__` of `list[int]` is not supported");
}
