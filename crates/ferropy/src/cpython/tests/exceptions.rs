use indoc::indoc;
use ruff_python_ast::PythonVersion;

use super::{mixed, modes};

#[test]
fn emits_exceptions() {
    let source = indoc! {r#"
        def raises(kind: int) -> None:
            if kind == 0:
                raise ValueError("value")
            if kind == 1:
                raise RuntimeError("chained") from KeyError("cause")
            raise

        def handles(items: list[int]) -> int:
            total = 0
            for item in items:
                try:
                    total += 10 // item
                    if item > 5:
                        break
                except (ZeroDivisionError, KeyError) as error:
                    print(error)
                    continue
                else:
                    total += 1
                finally:
                    total -= 1
            return total


        def untyped(x):
            return x
    "#};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.raises: native
    __main__.handles: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

#[test]
fn emits_with_statements() {
    let source = indoc! {"
        from typing import ContextManager

        def single(cm: ContextManager[int]) -> int:
            with cm as value:
                return value

        def multiple(
            first: ContextManager[int],
            second: ContextManager[int],
            items: list[int],
        ) -> int:
            total = 0
            for item in items:
                with first as a, second as b:
                    if item < 0:
                        continue
                    if item > 10:
                        break
                    total += a + b + item
            return total

        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.single: native
    __main__.multiple: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}
