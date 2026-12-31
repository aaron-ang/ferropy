use indoc::{formatdoc, indoc};

use crate::{
    differential::{self, assert_translation},
    support::Program,
};

#[test]
fn float_widening() {
    differential::compare(indoc! {"
        def half(x: float) -> float:
            return x / 2
        print(half(5))
        print(3 / 2)
    "});
}

#[test]
fn arithmetic_precedence() {
    differential::compare(indoc! {"
        print(2 + 3 * 4 == 14)
        print(not False)
    "});
}

#[test]
fn numeric_edges() {
    differential::compare(indoc! {"
        print(1e-5)
        print(1e20)
        print(9007199254740993 == 9007199254740992.0)
        print(9007199254740992.0 < 9007199254740993)
        print(9007199254740993 / 3)
        print(0 / -1)
    "});
}

#[test]
fn signed_bounds() {
    differential::compare(indoc! {"
        print(-9223372036854775808)
        for i in range(9223372036854775806, 9223372036854775807, 2):
            print(i)
    "});
}

#[test]
fn zero_division_raises() {
    let big = format!("1{}", "0".repeat(30));
    for expr in [
        "1 / zero",
        "1 // zero",
        "1 % zero",
        &format!("{big} // zero"),
        &format!("{big} % zero"),
        "True / False",
        "True // False",
        "True % False",
        "1.0 / fzero",
        "2.5 // fzero",
        "2.5 % fzero",
        "1.0 / zero",
        "2.5 // zero",
        "2.5 % zero",
        "1 / fzero",
        "1 // fzero",
        "1 % fzero",
        "2.5 % False",
        "True % fzero",
        "2j / zero",
        "1 / 0j",
    ] {
        differential::compare_error(&formatdoc! {"
            zero = 0
            fzero = 0.0
            print({expr})
        "});
    }
}

#[test]
fn promotion() {
    differential::compare(indoc! {"
        def inc(n: int) -> int:
            return n + 1
        x = 9223372036854775807
        x += 1
        print(x)
        print(-(-9223372036854775808))
        print(inc(x) * 2 - 1)
        print(0x1_0000_0000_0000_0000)
        print(18446744073709551617 > 18446744073709551616.0)
        for i in range(x, x + 2):
            print(i)
        x = inc(x)
        x += inc(x)
        print(x)
    "});
}

#[test]
fn floor_and_round() {
    differential::compare(indoc! {"
        print(-7 // 3)
        print(-7 % 3)
        print(7 // -3)
        print(7 % -3)
        print(-7 // -3)
        print(-9223372036854775808 // -1)
        print(-9223372036854775808 % -1)
        print(-9223372036854775808 % 3)
        print(9223372036854775807 % -2)
        print(1.0 // 0.1)
        print(4.0 % -2)
        print(-1 % 2.5)
        print(round(2.5))
        print(round(-3.5))
        print(round(2.675, 2))
        print(round(25, -1))
        print(round(-35.0, -1))
    "});
}

#[test]
fn numeric_annotations() {
    differential::compare(indoc! {"
        def integer(x: int) -> int:
            return x
        def real(x: float) -> float:
            return x
        def identity(z: complex) -> complex:
            return z
        def optional(x: float | None, z: complex | None) -> complex | None:
            if x is not None:
                return x
            return z
        print(optional(1, None), optional(None, 2.5), optional(None, 3j), optional(None, None))
        print(identity(real(integer(True))))
        print(identity(1))
        print(identity(1.5))
        print(identity(1 + 2j))
        print(real(2) + 1)
        print(identity(2j) * 3)
    "});
}

// An `int` parameter takes `PyInt` until a caller, a default or its own body
// can give it a `bool`, including through another parameter. A `float`
// parameter keeps an `int` argument's kind.
#[test]
fn exact_int_parameters() {
    assert_translation!(indoc! {r#"
        def show(x: int) -> str:
            return f"{x} {x + 1}"


        def inner(x: int) -> int:
            print(x)
            return x


        def outer(y: int) -> int:
            return inner(y)


        def default(x: int = True) -> int:
            return inner(x)


        def rebind(x: int) -> None:
            if x > 0:
                x = True
            print(x)


        def countdown(n: int) -> int:
            print(n)
            if n <= 0:
                return 0
            return down(n - 1)


        def down(n: int) -> int:
            return countdown(n)


        def twice(x: int) -> int:
            return x * 2


        def same(x: float) -> float:
            return x


        def half(x: float) -> float:
            return x / 2


        print(show(True), show(2))
        outer(True)
        default()
        default(5)
        rebind(5)
        rebind(-1)
        countdown(True)
        print(twice(21))
        b: int = False
        print(show(b))
        xs: list[int] = [True, 2]
        for v in xs:
            print(show(v))
        print(same(3), same(3.0), half(5), half(True))
    "#});
}

#[test]
fn exact_int_returns() {
    assert_translation!(indoc! {"
        def twice(x: int) -> int:
            return x * 2


        def maybe(x: int | None) -> int | None:
            return x


        def relay(x: int) -> int:
            return choose(x)


        def choose(x: int) -> int:
            if x:
                return x
            return False


        print(twice(twice(3)), maybe(maybe(4)), maybe(None))
        print(relay(0), relay(1))
    "});
}

#[test]
fn exact_optional_int_parameters() {
    assert_translation!(include_str!("../fixtures/optional_int_parameters.py"));
}

#[test]
fn rejects_complex_ordering_operators() {
    let reports = ["1j < 2", "1j % 2", "1j // 2"]
        .map(|expr| differential::rejected(&format!("print({expr})\n")))
        .concat();
    insta::assert_snapshot!(reports, @"
    input.py:1:7: error[unsupported-operator] Operator `<` is not supported between objects of type `complex*` and `Literal[2]`
    input.py:1:7: error[unsupported-operator] Operator `%` is not supported between objects of type `complex*` and `Literal[2]`
    input.py:1:7: error[unsupported-operator] Operator `//` is not supported between objects of type `complex*` and `Literal[2]`
    ");
}

#[test]
fn complex() {
    differential::compare(indoc! {"
        z = complex(3, 4)
        print(z.real)
        print(z.imag)
        print(z.conjugate())
        print(abs(z))
        print((1 + 2j) * (3 - 4j))
        print((1 + 2j) / (3 - 4j))
        print(2j == complex(0, 2))
        print(-0j)
        print(complex(-0.0, -0.0))
        print(complex(1e300, 1e-6))
        print(complex(1e999, 1e999 - 1e999))
    "});
}

#[test]
fn numeric_order() {
    differential::compare(indoc! {"
        def left() -> int:
            print(1)
            return 9223372036854775807
        def right() -> int:
            print(2)
            return 1
        print(left() + right())
        print(left() / right())
        print(left() > right())
    "});
}

#[test]
fn huge_int_arithmetic() {
    let huge = format!("1{}", "0".repeat(400));
    differential::compare(&formatdoc! {"
        x = {huge}
        print(x / x)
        print(-1 / x)
        print(x % -3)
        print(x > 1e308)
    "});
}

#[test]
fn bool_widening() {
    differential::compare(indoc! {"
        x: int = True
        print(x)
        x = 2
        print(x + 1)
        print('PyInt Op Complex64')
    "});
}

#[test]
fn mixed_complex() {
    let source = indoc! {"
        def scale(z: complex, x: float) -> complex:
            return z * x
        inf = 1e999
        print(scale(complex(inf, 0), 2.0))
        print(-1.0 * 0j)
        print(1.0 + complex(-0.0, -0.0))
        print(1.0 - 0j)
        print(complex(inf, inf) / 2.0)
        print(1 / complex(inf, 0))
        print(complex(inf, inf) * complex(1, 0))
    "};
    differential::compare(source);
}

#[test]
fn complex_division_by_zero_raises() {
    differential::compare_error("print(1j / 0)\n");
}

#[test]
fn integer_operations_on_edge_values() {
    differential::compare(Program::fixture("exhaustive", "integers.py"));
}

#[test]
fn float_operations_on_edge_values_and_short_texts() {
    differential::compare(Program::fixture("exhaustive", "floats.py"));
}

#[test]
fn lists_of_edge_numbers() {
    differential::compare(Program::fixture("exhaustive", "number_lists.py"));
}
