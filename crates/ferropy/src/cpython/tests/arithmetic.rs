use indoc::indoc;
use ruff_python_ast::PythonVersion;

use super::{mixed, modes};

#[test]
fn emits_arithmetic() {
    let source = indoc! {r"
        import math

        def arithmetic(n: int, x: float) -> float:
            total = 0
            i = 0
            while i < n:
                if i % 3 == 0 and i != 6:
                    total += i * 2
                elif not i > 7:
                    total -= 1
                else:
                    break
                i += 1
            else:
                total = -total
            return total / 2 + x ** 2 - math.sqrt(x)


        def untyped(x):
            return x
    "};
    let mixed = mixed(source, PythonVersion::PY314).unwrap();
    insta::assert_snapshot!(mixed.code);
    insta::assert_snapshot!(modes(&mixed), @"
    __main__.arithmetic: native
    __main__.untyped: unproven, ty cannot prove its types
    the top level of `__main__`: proven, a module's top level
    ");
}
