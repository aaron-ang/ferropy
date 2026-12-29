use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn chained_comparisons() {
    differential::compare(indoc! {r#"
        def noisy(n: int) -> int:
            print("noisy", n)
            return n

        def text(s: str) -> str:
            print("text", s)
            return s

        def items(n: int) -> list[int]:
            print("items", n)
            return [n, n + 1]

        def optional(n: int) -> int | None:
            print("optional", n)
            return n if n > 0 else None

        def between(low: int, n: int, high: int) -> bool:
            return low <= n < high

        # Each operand runs once, in order, up to the first false comparison.
        print(noisy(1) < noisy(2) < noisy(3) < noisy(3) < noisy(4))
        print(noisy(3) < noisy(2) < noisy(1))
        print(1 < noisy(2) < 3.5, 1.5 < noisy(1) <= 2)
        print(between(1, 1, 2), between(1, 2, 2), between(2, 1, 2))
        n = 5
        print(0 <= n < 10, 0 <= n < n, 0 < n == 5 != 6)
        print("a" <= text("b") <= "z", "a" < text("c") < text("b") < text("d"))
        print(items(1) < items(2) <= items(2), items(1) == items(1) == items(2))
        print((1, 2) == (1, 2) != (1, 3))
        print(noisy(1) in items(1) == items(1), noisy(5) in items(5) in [items(5)])
        print(noisy(1) not in items(2) != items(3), "b" in text("abc") in text("xabcx"))
        print({1} < {1, 2} <= {1, 2, 3}, {1} == {1} == {2})
        print(optional(1) is not None is not None, None is None is None)
        print(optional(0) is None is None, optional(1) == optional(1) == 1)
        print(1 == True == 1.0, not 1 < 2 < 3, (1 < 2) == (2 < 3) == True)
        if 1 < noisy(3) < 5 and not 1 < noisy(7) < 5:
            print("in range")
        while 0 < n < 10:
            n += 3
        print(n, [i for i in range(9) if 2 < i < 6])
    "#});
}

#[test]
fn chained_comparison_errors() {
    differential::compare_error(indoc! {r"
        def fail() -> int:
            print('fail')
            return 1 // 0
        print(2 < 1 < fail())
        print(1 < 2 < fail())
    "});
}

// Locals and literals are read in place instead of from temporaries.
#[test]
fn chained_comparison_operands() {
    assert_translation!(indoc! {"
        def between(low: int, n: int, high: int) -> bool:
            return low <= n < high
        print(between(1, 2, 3), 0 <= len('ab') < 3)
    "});
}

#[test]
fn rejects_unsupported_chained_comparisons() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(xs: list[int], y: int | None) -> None:
            print(xs is xs is None)
            print(xs is None is xs)
            print(1 < 2 < 'a')
            print(1 < y < 3)
            print(y == 1 < 3)
    "}), @r#"
    input.py:2:11: error[unsupported-syntax] identity comparison where neither operand is known to be an object, a class or `None` is not supported yet
    input.py:4:11: error[dynamic-type] `1 < 2 < 'a'` has type Unknown
    input.py:4:15: error[unsupported-operator] Operator `<` is not supported between objects of type `Literal[2]` and `Literal["a"]`
    input.py:5:11: error[unsupported-operator] Operator `<` is not supported between objects of type `Literal[1]` and `int | None`
    input.py:5:11: error[dynamic-type] `1 < y < 3` has type Unknown
    input.py:5:15: error[unsupported-union] `y` has union type int | None where it needs one type
    input.py:5:15: error[unsupported-operator] Operator `<` is not supported between objects of type `int | None` and `Literal[3]`
    "#);
}
