use indoc::indoc;

use super::report;

#[test]
fn suppressed_errors_in_values_of_variables() {
    let errors = report(indoc! {r#"
        a: list[int] = None  # type: ignore
        b: int = "a"  # ty: ignore[invalid-assignment]
        c: int
        d: int
        c, d = "x", "y"  # type: ignore
        for c in ["a"]:  # type: ignore
            print(c)
        if c := "a":  # type: ignore
            print(c)
        b += 1.5  # type: ignore
        e: dict[str, int] = {}
        e["a"] = "b"  # type: ignore
        e[1] = 2  # type: ignore
        e["a"] += 0.5  # type: ignore
        for e["a"] in ["b"]:  # type: ignore
            print(e)
        e["a"], c = "b", 1  # type: ignore
        a.append("b")  # type: ignore


        class Item:
            f: list[int] = None  # type: ignore

            def __init__(self) -> None:
                self.g: int = None  # type: ignore


        Item().g = "a"  # type: ignore
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:1:16: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:2:10: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:5:8: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:5:13: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:6:5: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:8:9: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:10:1: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:12:1: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:13:1: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:14:1: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:15:5: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:17:1: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:18:10: error[unsupported-syntax] suppressing the type error `invalid-argument-type` is not supported
    input.py:22:20: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:25:23: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    input.py:28:1: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported
    ");
}

#[test]
fn suppressed_errors_in_functions() {
    let errors = report(indoc! {r#"
        from collections.abc import Iterator


        def defaults(x: list[int] = None) -> None:  # type: ignore
            print(x)


        def returns() -> int:
            return "a"  # type: ignore


        def ends(x: int) -> int:  # type: ignore
            if x:
                return 1


        def yields() -> Iterator[int]:
            yield "a"  # type: ignore


        def extends(xs: list[int], more: list[str]) -> None:
            xs += more  # type: ignore


        class Base:
            def run(self) -> int:
                return 1


        class Child(Base):
            def run(self) -> str:  # type: ignore
                return "a"


        defaults(None)  # type: ignore
        defaults(y=1)  # type: ignore
        ends()  # type: ignore
        ends(**{"x": "a"})  # type: ignore
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:4:14: error[unsupported-syntax] suppressing the type error `invalid-parameter-default` is not supported
    input.py:9:12: error[unsupported-syntax] suppressing the type error `invalid-explicit-return` is not supported
    input.py:12:21: error[unsupported-syntax] suppressing the type error `invalid-implicit-return` is not supported
    input.py:18:11: error[unsupported-syntax] suppressing the type error `invalid-yield` is not supported
    input.py:22:5: error[unsupported-syntax] suppressing the type error `unsupported-operator` is not supported
    input.py:31:9: error[unsupported-syntax] suppressing the type error `incompatible-method-override` is not supported
    input.py:35:10: error[unsupported-syntax] suppressing the type error `invalid-argument-type` is not supported
    input.py:36:10: error[unsupported-syntax] suppressing the type error `unknown-argument` is not supported
    input.py:37:1: error[unsupported-syntax] suppressing the type error `missing-argument` is not supported
    input.py:38:6: error[unsupported-syntax] suppressing the type error `invalid-argument-type` is not supported
    ");
}

#[test]
fn suppressing_the_errors_of_a_file() {
    let errors = report(indoc! {r#"
        # type: ignore
        x: int = "a"
    "#});
    insta::assert_snapshot!(errors, @"input.py:2:10: error[unsupported-syntax] suppressing the type error `invalid-assignment` is not supported");
}
