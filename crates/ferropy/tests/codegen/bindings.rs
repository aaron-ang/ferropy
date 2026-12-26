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
