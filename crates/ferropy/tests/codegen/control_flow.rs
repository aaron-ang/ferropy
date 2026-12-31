use indoc::indoc;

use crate::differential::{self, assert_translation};
use crate::support::{self, Program};

#[test]
fn assignment() {
    differential::compare(indoc! {"
        n = 7
        print(n)
    "});
}

#[test]
fn rejects_unresolved_references() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(1)
        print(missing)
    "}), @"input.py:2:7: error[unresolved-reference] Name `missing` used when not defined");
}

#[test]
fn rejects_unannotated_parameters() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(x):
            return x
    "}), @"
    input.py:1:5: error[missing-annotation] unannotated return for `f`
    input.py:1:7: error[missing-annotation] unannotated parameter `x`
    ");
}

#[test]
fn fibonacci() {
    assert_translation!(include_str!("../fixtures/fib.py"));
}

#[test]
fn short_circuit_and() {
    differential::compare(indoc! {"
        def noisy() -> bool:
            print(1)
            return True
        print(False and noisy())
    "});
}

#[test]
fn elif() {
    differential::compare(indoc! {"
        if False:
            print(1)
        elif True:
            print(2)
        else:
            print(3)
    "});
}

#[test]
fn conditional_expressions() {
    differential::compare(indoc! {r#"
        def noisy(n: int) -> int:
            print("noisy", n)
            return n

        def describe(y: int | None, z: int | float, c: bool) -> None:
            print(y + 1 if y is not None else 0, 0 if y is None else y - 1)
            print(y if c else "none", z if c else None, [1] if c else None)
            print((y if c else 1) if not c else (z if c else 3), 1 if c else True)

        xs = [1, 2]
        print(noisy(1) if len(xs) > 1 else noisy(2))
        print(noisy(1) if not xs else noisy(2))
        describe(None, 2, True)
        describe(3, 2.5, False)
        print(f"{'yes' if xs else 'no'}")
        n = 0
        while (n if n < 3 else 0) < 2:
            n += 1
        print(n)
        while n < 4 if xs else False:
            n += 1
        if (len(xs) > 1) if n else False:
            print(n)
        inf = 1e309
        nan = inf - inf
        m = nan if xs else 0.0
        print([m] == [nan], m in [nan])
    "#});
}

#[test]
fn conditional_expressions_keep_booleans() {
    differential::compare(indoc! {r#"
        def get(d: dict[str, int], k: str) -> int | None:
            return d.get(k)

        def show(d: dict[str, int], c: bool, n: int = 1) -> None:
            v = get(d, "b") if c else None
            print(v, d["b"] if c else 3, (d["b"] if c else None) if n else 7)
            m: int = 2 if not c else d["b"]
            print(m, m + 1, {(d["b"] if c else 0): [d["b"] if c else 4]})
            xs = [1, 2, 3]
            print(xs[:(d["b"] if c else None)], xs[(d["b"] if c else None):])
            print(xs[::(d["b"] if c else None)], xs[:v])

        show({"b": 1}, True)
        show({"b": True}, True)
        show({"b": True}, False)
    "#});
}

#[test]
fn while_countdown() {
    differential::compare(indoc! {"
        n = 3
        while n > 0:
            n = n - 1
        print(n)
    "});
}

#[test]
fn range_bound_once() {
    differential::compare(indoc! {"
        def end() -> int:
            print(9)
            return 3
        for i in range(end()):
            print(i)
    "});
}

#[test]
fn descending_range() {
    assert_translation!(indoc! {"
        for i in range(3, 1):
            print(i)
        for i in range(4, 0, -2):
            print(i)
    "});
}

#[test]
fn wide_range() {
    assert_translation!(indoc! {"
        for i in range(9223372036854775806, 9223372036854775809):
            print(i)
        for i in range(-9223372036854775808, -9223372036854775811, -2):
            print(i)
    "});
}

#[test]
fn rejects_a_zero_range_step() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        for i in range(0, 3, 0):
            print(i)
    "}), @"input.py:1:22: error[unsupported-operation] `range` step of zero is not supported");
}

#[test]
fn constant_returns() {
    assert_translation!(indoc! {"
        def f() -> int:
            if True:
                return g()
        def g() -> int:
            while True:
                return 3
        print(f())
    "});
}

#[test]
fn loop_accumulator() {
    differential::compare(indoc! {"
        def total(n: int) -> int:
            s = 0
            for i in range(n):
                s += i
            return s
        print(total(5))
    "});
}

#[test]
fn rust_keyword() {
    differential::compare(indoc! {"
        if True:
            match = 1
        print(match)
    "});
}

#[test]
fn branch_local() {
    differential::compare(indoc! {"
        def pick(b: bool) -> str:
            if b:
                return 'a'
            else:
                x = 'b'
            return x
        print(pick(False))
    "});
}

#[test]
fn annotated_initializer() {
    differential::compare(indoc! {"
        x: float = 3
        print(x)
        print(-x + 1)
    "});
}

#[test]
fn rejects_unsupported_code_before_writing_output() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(1)
        import json
    "}), @"input.py:2:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        for i in range(0):
            print(i)
        print(i)
    "}), @"input.py:3:7: error[unresolved-reference] Name `i` used when not defined");
    // A module value is rejected even where it only receives a method call.
    insta::assert_snapshot!(differential::rejected("__import__('math').floor(1.5)\n"), @"input.py:1:1: error[unsupported-syntax] an attribute of a module that an expression computes is not supported");
}

#[test]
fn partial_branch_assignment() {
    differential::compare(indoc! {"
        def f(b: bool) -> int:
            if b:
                n = 1
            n = 2
            return n
        print(f(False))
    "});
}

#[test]
fn shadowed_print() {
    differential::compare(indoc! {"
        def print(x: int) -> int:
            return x
        print(1)
    "});
}

#[test]
fn shadowed_range() {
    differential::compare(indoc! {"
        def range(n: int) -> str:
            return 'ab'
        for i in range(2):
            print(i)
    "});
}

#[test]
fn rejects_reading_a_loop_variable_after_the_loop() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        for i in range(2):
            print(i)
        print(i)
    "}), @"input.py:3:7: error[possibly-unbound] reading `i` before every path assigns it is not supported");
}

#[test]
fn minimum_range_step() {
    differential::compare(indoc! {"
        for i in range(2, -2, -9223372036854775808):
            print(i)
    "});
}

#[test]
fn nested_loops() {
    differential::compare(indoc! {"
        def noisy() -> bool:
            print(42)
            return True
        print(True or noisy())
        for i in range(2):
            for j in range(1, 3):
                print(i * 10 + j)
    "});
}

#[test]
fn runtime_errors() {
    differential::compare_error(indoc! {"
            def divide(x: int) -> float:
                print(x)
                return 1 / x
            print(divide(0))
        "});
    differential::compare_error("print(round(1e999))\n");
    differential::compare_error(indoc! {"
            x = 1
            for i in range(4300):
                x = x * 10
            print(len('ok'))
            print(x)
        "});
    differential::compare_error("print(round(1e999 - 1e999))\n");
    differential::compare_error(&format!("print(1{} / 1)\n", "0".repeat(400)));
}

#[test]
fn scalar_shadowing() {
    differential::compare(indoc! {"
        def len(x: str) -> int:
            return 7
        def complex(x: int) -> int:
            return x
        def round(x: int) -> int:
            return x + 1
        def abs(x: int) -> int:
            return x - 1
        print(len('abc'))
        print(complex(2))
        print(round(4))
        print(abs(4))
    "});
}

#[test]
fn rejects_unsupported_python_versions() {
    let rejection = |version| support::rejection("print(1)\n", &["--python-version", version]);
    insta::assert_snapshot!(rejection("3.10"), @"Error: Python 3.10 from --python-version is unsupported; ferropy supports 3.11 to 3.15. Pass --python-version to choose a supported release.");
    insta::assert_snapshot!(rejection("3.16"), @"Error: Python 3.16 from --python-version is unsupported; ferropy supports 3.11 to 3.15. Pass --python-version to choose a supported release.");
}

#[test]
fn control_flow() {
    differential::compare(indoc! {"
        def first_even() -> int:
            n = 0
            while True:
                n += 1
                if n % 2 == 0:
                    break
            return n

        def report(n: int) -> None:
            if n < 0:
                return
            print('n', n)

        for i in range(5):
            if i == 2:
                continue
            print(i)
        report(-1)
        report(first_even())
        print(1, 2.5, True, 'x', 1j, None)
        print()
    "});
}

#[test]
fn unreachable_code() {
    assert_translation!(indoc! {"
        def first(x: int) -> int:
            if x > 0:
                return 1
            else:
                return 2
            after = 'text' + x
            return after

        def second(x: int) -> int:
            if x > 0:
                return 1
            elif True:
                return 2
            else:
                return 3

        def third(x: int) -> int:
            if x > 0:
                y = 1
            elif True:
                y = 2
            else:
                return 0
            return y

        n = 0
        while True:
            n = n + 1
            if n > 2:
                break
        if False:
            print('dead', n + 'text')
        print(first(3), first(-3), n, second(-1), third(-1))
    "});
}

// A docstring or any other string literal statement emits nothing, and a
// module docstring before `Final` literals keeps them constants.
#[test]
fn bindings_beside_clauses_that_never_run() {
    differential::compare(indoc! {r#"
        def kind(a: int | str) -> str:
            if isinstance(a, int):
                name = "int"
            elif isinstance(a, str):
                name = "str"
            else:
                name = 1 + "never"
            return name

        def literal() -> None:
            k = 1
            if k == 1:
                z = 3
            else:
                print("never")
            print(z)
            for i in range(2):
                if k == 2:
                    print("never")
                else:
                    y = i
                print(y)
            try:
                if k == 1:
                    w = 4
                else:
                    print("never")
            except ValueError:
                return
            finally:
                print("finally")
            print(w)

        print(kind(1), kind("a"))
        literal()
        k = 1
        if k == 1:
            z = 5
        else:
            print("never")
        print(z)
    "#});
}

#[test]
fn rejects_names_that_a_changed_literal_leaves_unbound() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        k = 1
        def change() -> None:
            global k
            k = 2
        change()
        if k == 1:
            z = 3
        else:
            print(k)
        print(z)
    "}), @"input.py:10:7: error[possibly-unbound] reading `z` before every path assigns it is not supported");
}

#[test]
fn rejects_loop_variables_without_a_possible_value() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        for a in range(3):
            if a == 1:
                print(a)
            elif a == 1:
                print(a)
    "}), @"input.py:5:15: error[unsupported-type] `a` has type Never");
}

#[test]
fn docstrings() {
    assert_translation!(indoc! {r#"
        """Count things.

        >>> count(3)
        3
        """
        from typing import Final

        STEP: Final = 1


        def count(n: int) -> int:
            """Return `n`, one step at a time."""
            total = 0
            for _ in range(n):
                "a string statement in a loop"
                total += STEP
            return total


        def nothing() -> None:
            '''Only a docstring.'''


        "a string statement" " implicitly concatenated"
        nothing()
        print(count(3))
    "#});
}

#[test]
fn rejects_reading_docstrings() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        """Doc."""
        print(__doc__)
    "#}), @"input.py:2:7: error[unsupported-operation] reading `__doc__` is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def f() -> None:
            """Doc."""
            print(__doc__)
    "#}), @"input.py:3:11: error[unsupported-operation] reading `__doc__` is not supported");
}

#[test]
fn optional_narrowing() {
    differential::compare(indoc! {"
        from typing import Optional


        def find(xs: list[int], target: int) -> int | None:
            for i in range(len(xs)):
                if xs[i] == target:
                    return i
            return None


        def first(xs: list[str]) -> Optional[str]:
            if len(xs) > 0:
                return xs[0]


        r = find([4, 5, 6], 5)
        print(r, find([1], 9), first([]), first(['a']))
        if r is not None:
            print(r + 1)
        if r:
            print('truthy', r)
        z = find([0], 0)
        if not z:
            print('falsy', z, z is None, z == 0, z != None)
        d = {'a': 1}
        v = d.get('a')
        print(v, d.get('b'), v == 1, d.get('b') is None)
        items: list[int | None] = [1, None, True]
        for item in items:
            if item is not None:
                print(item, repr(item))
            else:
                print('none', repr(item))
        first_item = items[0]
        if first_item is not None:
            print(first_item + 1)
        n: int | None = None
        while n is None or n < 3:
            if n is None:
                n = 0
            else:
                n = n + 1
        print(n)
    "});
}

#[test]
fn union_values() {
    differential::compare(indoc! {"
        from typing import Union


        def label(x: Union[int, str]) -> str:
            if isinstance(x, int):
                return 'int ' + repr(x + 1)
            return 'str ' + x


        def pick(flag: bool) -> int | str | None:
            if flag:
                return 'yes'


        x = 1
        print(x, isinstance(x, (int, float)), isinstance(x, bool))
        x = 'a'
        print(x, isinstance(x, str), isinstance(x, (int, float)))
        print(label(3), label('b'), label(True), pick(True), pick(False))
        y: int | str | None = None
        print(y is None, y == None, repr(y))
        y = 0
        print(y is None, y == 0, not y, repr(y))
        y = '0'
        print(y == '0', repr(y), [y] == ['0'])
        print(isinstance(pick(True), str), isinstance(pick(False), str))
    "});
}

#[test]
fn literal_defaults() {
    differential::compare(indoc! {"
        def greet(name: str | None = None, times: int = 2, loud: bool = False) -> str:
            if name is None:
                name = 'world'
            if loud or times > 2:
                return name + '!'
            return name


        def scale(x: float = -1.5, y: complex = 2j) -> complex:
            return x * y


        print(greet(), greet('ann'), greet('bo', 3), greet(None, 1, True))
        print(scale(), scale(2), scale(1, 1j))
    "});
}

#[test]
fn union_boundaries() {
    differential::compare(indoc! {"
        def f(x: bool | None) -> bool | None:
            return x


        def g() -> int | str:
            while True:
                return 1


        def h(flag: bool) -> int | str | None:
            if flag:
                return 1


        print(f(True), f(None), g(), h(False))
        ys: list[int] | str = [1, 2]
        ys = 'ab'
        print('a' in ys)
    "});
}

#[test]
fn loop_else() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator

        def find(xs: list[int], wanted: int) -> str:
            index = 0
            for x in xs:
                if x == wanted:
                    result = f"at {index}"
                    break
                index += 1
            else:
                result = "missing"
            return result

        print(find([1, 2, 3], 2), find([1, 2, 3], 5), find([], 1))

        def prime(n: int) -> bool:
            for d in range(2, n):
                if n % d == 0:
                    break
            else:
                return True
            return False

        print([n for n in range(2, 20) if prime(n)])

        def countdown(n: int, stop: int) -> int:
            while n > 0:
                if n == stop:
                    break
                n -= 1
            else:
                print("reached zero")
                n = -1
            return n

        print(countdown(3, 5), countdown(3, 1), countdown(0, 0))

        # A `break` or `continue` in an `else` belongs to the enclosing loop.
        for i in range(5):
            for j in range(3):
                if i == j:
                    print("inner break", i)
                    break
            else:
                if i == 3:
                    print("continue", i)
                    continue
                print("outer break", i)
                break
            print("after", i)
        else:
            print("not reached")

        def drain(rows: list[list[int]]) -> None:
            while len(rows) > 0:
                row = rows.pop()
                while len(row) > 0:
                    if row.pop() == 3:
                        break
                else:
                    continue
                print("left", rows)
                break

        drain([[1, 2], [3], [4, 5]])

        def endless(xs: list[int]) -> int:
            while True:
                x = xs.pop()
                if x > 1:
                    found = x
                    break
            else:
                print("not reached")
            return found

        print(endless([5, 1, 0]))

        def loops_forever(xs: list[int]) -> int:
            while True:
                for x in xs:
                    if x > 2:
                        break
                    if x == 2:
                        continue
                else:
                    return len(xs)
                xs.pop()

        print(loops_forever([1, 2, 5, 7]))

        for x, y in (((a, b) for a in range(3) for b in range(3) if a != b)):
            if x + y == 3:
                print("pair", x, y)
                break
            if x == 1:
                continue
        else:
            print("no pair")
        for x in (a * 2 for a in range(3) if a):
            if x == 7:
                break
        else:
            print("no seven")

        def lines(n: int) -> Iterator[int]:
            return (i for i in range(n))

        for line in lines(3):
            if line == 3:
                break
        else:
            print("lines")
    "#});
}

#[test]
fn loop_else_around_try() {
    differential::compare(indoc! {r#"
        def scan(xs: list[int], stop: int, skip: int) -> str:
            log = ""
            for x in xs:
                try:
                    if x == stop:
                        found = f"found {x}"
                        break
                    if x == skip:
                        continue
                    log += f"{10 // x} "
                except ZeroDivisionError:
                    log += "zero "
                    if stop == 0:
                        found = "divided"
                        break
                else:
                    log += "ok "
                finally:
                    log += f"done {x} "
            else:
                found = "none"
            return f"{found}: {log}"

        print(scan([1, 2, 3], 2, 9))
        print(scan([1, 2, 3], 9, 2))
        print(scan([4, 0, 5], 9, 9))
        print(scan([4, 0, 5], 0, 9))

        # The `else` clause of an inner loop leaves or continues the outer
        # loop through the `finally` clause around both.
        def nested(limit: int, last: int) -> list[str]:
            out: list[str] = []
            for i in range(limit):
                try:
                    try:
                        for j in range(3):
                            if i == j:
                                out.append(f"inner {i}")
                                break
                        else:
                            if i == last:
                                out.append("leave")
                                break
                            out.append("again")
                            continue
                        out.append(f"after {i}")
                    finally:
                        out.append("first")
                finally:
                    out.append("second")
            else:
                out.append("completed")
            return out

        print(nested(2, 3))
        print(nested(5, 3))
        print(nested(6, 4))

        def finish(xs: list[int]) -> int:
            total = 0
            while len(xs) > 0:
                try:
                    total += xs.pop()
                finally:
                    for x in xs:
                        if x < 0:
                            break
                    else:
                        if total > 5:
                            break
                        continue
                    total += 100
            else:
                total = -total
            return total

        print(finish([1, 2, 3]), finish([-1, 2, 3]), finish([9, 1, 6]))

        def pairs(stop: int) -> str:
            for x in (a * b for a in range(3) for b in range(3)):
                try:
                    if x == stop:
                        break
                    if x == 1:
                        continue
                finally:
                    print("pair", x)
            else:
                return "all"
            return "some"

        print(pairs(2), pairs(7))
    "#});
}

#[test]
fn try_in_loop_else_and_loop_else_in_try() {
    differential::compare(indoc! {r#"
        # Nothing in the inner clause leaves the outer loop.
        for i in range(3):
            for j in range(2):
                if i == j:
                    break
            else:
                try:
                    print("else", i)
                finally:
                    print("finally", i)

        def raises(xs: list[int]) -> str:
            try:
                for x in xs:
                    if 1 // x > 1:
                        break
                else:
                    print("else", 1 // len(xs))
                    return "end"
                return "break"
            except ZeroDivisionError:
                return "zero"

        print(raises([1]), raises([0]), raises([]))
    "#});
}

#[test]
fn names_bound_around_try_in_loop_else() {
    differential::compare(indoc! {r#"
        def bound(xs: list[int], stop: int) -> str:
            for x in xs:
                try:
                    try:
                        if x == stop:
                            a = "a"
                            break
                        if x == 0:
                            a = "zero"
                            break
                    finally:
                        b = f"b{x}"
                finally:
                    c = f"c{x}"
            else:
                a = b = c = "-"
            return a + b + c

        print(bound([1, 2], 2), bound([1, 0], 2), bound([1], 2))

        def deleted(xs: list[int]) -> int:
            for x in xs:
                y = x
                try:
                    if x > 1:
                        break
                finally:
                    del y
                    y = -x
            else:
                y = 0
            return y

        print(deleted([1, 2]), deleted([1]))
    "#});
}

#[test]
fn rejects_jumps_outside_a_loop_once() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def stop(n: int) -> None:
            for _ in range(n):
                print(n)
            else:
                break


        def skip() -> None:
            continue


        stop(1)
        skip()
    "}), @"
    input.py:5:9: error[invalid-syntax] `break` outside loop
    input.py:9:5: error[invalid-syntax] `continue` outside loop
    ");
}

#[test]
fn functions_that_end_in_a_loop_or_a_condition() {
    differential::compare(Program::fixture("exhaustive", "endings.py"));
}

#[test]
fn debug_is_true() {
    differential::compare(indoc! {r#"
        def level() -> int:
            if __debug__:
                return 1
            return 2


        if not __debug__:
            print("optimized")
        checked: bool = __debug__
        print(__debug__, checked, level())
    "#});
}
