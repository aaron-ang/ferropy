use indoc::indoc;
use ruff_python_ast::PythonVersion;

use super::{mixed, modes};

#[test]
fn emits_functions() {
    let source = indoc! {r"
        def twice() -> int:
            return 1

        def twice() -> int:
            return 2

        def keywords(a: int, /, b: int, c: int = 3, *, d: int, e: int = 5) -> int:
            return a + b + c + d + e


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.twice: native
    __main__.twice: native
    __main__.keywords: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}
