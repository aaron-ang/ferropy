use indoc::indoc;
use ruff_python_ast::PythonVersion;

use super::{mixed, modes};

// A swap moves native numbers without boxing them, and builds no tuple. Its
// stores run last first, as `CPython` compiles them.
#[test]
fn emits_unpacking() {
    let source = indoc! {"
        def swap(a: int, b: int) -> int:
            a, b = b, a + b
            return a

        def unpack(value: list[int], items: dict[str, int]) -> int:
            items['a'], first = value
            first, *rest = value
            return first + len(rest)

        def store(xs: list[int], i: int) -> None:
            xs[i], xs[i + 1] = xs[i + 1], xs[i]

        def constants() -> int:
            a, b = 1, 2
            return a + b

        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.swap: native
    __main__.unpack: native
    __main__.store: native
    __main__.constants: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}

// The functions that the fixture leaves to source show no difference from
// `CPython`, so this pins which run natively.
#[test]
fn places_unpacking() {
    let source = include_str!("../../../tests/fixtures/unpacking.py");
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(modes(&mixed));
}
