use indoc::indoc;
use ruff_python_ast::PythonVersion;

use super::{mixed, modes};

#[test]
fn emits_range_loops() {
    let source = indoc! {r"
        def counts(n: int, step: int) -> int:
            total = 0
            for i in range(n):
                total += i
            for i in range(1, n):
                if i == step:
                    continue
                total -= i
            for i in range(n, 0, -step):
                if i < 0:
                    break
            else:
                total = 0
            return total


        def rebinds(n: int) -> str:
            x = 'none'
            for x in range(n):
                pass
            return str(x)


        # A `bool` bound is not counted natively.
        def flags(flag: bool) -> int:
            total = 0
            for i in range(flag):
                total += i
            return total


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.counts: native
    __main__.rebinds: native
    __main__.flags: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

#[test]
fn emits_shadowed_range_loops() {
    let source = indoc! {r"
        def range(n: int) -> list[int]:
            return [n]


        def shadowed(n: int) -> int:
            total = 0
            for i in range(n):
                total += i
            return total


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.range: native
    __main__.shadowed: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

#[test]
fn emits_list_loops() {
    let source = indoc! {r"
        def lists(items: list[int], table: dict[str, int]) -> int:
            total = 0
            for item in items:
                total += item
            for key in table:
                total += len(key)
            return total


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.lists: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}
