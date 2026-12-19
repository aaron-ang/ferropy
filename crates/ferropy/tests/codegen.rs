#[path = "codegen/corpus.rs"]
mod corpus;
#[path = "codegen/cycles.rs"]
mod cycles;
#[path = "codegen/differential.rs"]
mod differential;
#[path = "codegen/library.rs"]
mod library;
#[path = "codegen/native.rs"]
mod native;
#[path = "codegen/repr.rs"]
mod repr;
mod support;

use std::{
    fs::{self, File},
    io::{BufRead as _, BufReader, Read as _},
    process::{Command, Stdio},
};

use indoc::{formatdoc, indoc};

use differential::assert_translation;
use support::{Program, RELEASES};

#[test]
fn assignment() {
    assert_translation!(indoc! {"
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
fn string_reuse() {
    assert_translation!(indoc! {"
        def echo(s: str) -> str:
            return s
        s = 'café'
        print(echo(s) + s)
    "});
}

#[test]
fn string_append() {
    assert_translation!(indoc! {"
        def build(n: int) -> str:
            s = ''
            for i in range(n):
                s = s + 'é,'
                s += 'x'
            return s
        def double(s: str) -> str:
            t = s
            s = s + s
            s += s[0]
            return t + '|' + s
        prefix = 'a'
        alias = prefix
        prefix += 'b'
        prefix = prefix + alias
        print(build(2), double('ab'), prefix, alias)
        GREETING = 'hi'
        def greet() -> str:
            return GREETING
        GREETING = GREETING + '!'
        print(greet())
    "});
}

#[test]
fn float_widening() {
    assert_translation!(indoc! {"
        def half(x: float) -> float:
            return x / 2
        print(half(5))
        print(3 / 2)
    "});
}

#[test]
fn arithmetic_precedence() {
    assert_translation!(indoc! {"
        print(2 + 3 * 4 == 14)
        print(not False)
    "});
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
    assert_translation!(include_str!("fixtures/fib.py"));
}

#[test]
fn short_circuit_and() {
    assert_translation!(indoc! {"
        def noisy() -> bool:
            print(1)
            return True
        print(False and noisy())
    "});
}

#[test]
fn elif() {
    assert_translation!(indoc! {"
        if False:
            print(1)
        elif True:
            print(2)
        else:
            print(3)
    "});
}

#[test]
fn while_countdown() {
    assert_translation!(indoc! {"
        n = 3
        while n > 0:
            n = n - 1
        print(n)
    "});
}

#[test]
fn range_bound_once() {
    assert_translation!(indoc! {"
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
fn dict_views_reject_targets_without_types() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> None:
            d = {}
            for k in d.keys():
                pass
    "}), @"input.py:3:9: error[dynamic-type] `k` has type Unknown");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> None:
            d = {}
            for v in d.values():
                pass
    "}), @"input.py:3:9: error[dynamic-type] `v` has type Unknown");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> None:
            d = {}
            for k, v in d.items():
                pass
    "}), @"
    input.py:3:9: error[dynamic-type] `k` has type Unknown
    input.py:3:12: error[dynamic-type] `v` has type Unknown
    ");
}

#[test]
fn dict_view_targets() {
    assert_translation!(indoc! {"
        def show(d: dict[str, int], pairs: dict[str, tuple[int, int]]) -> None:
            for k, v in d.items():
                print(k, v)
            for item in d.items():
                print(item)
            for k, pair in pairs.items():
                a, b = pair
                print(k, a + b)


        show({'x': 1, 'y': 2}, {'p': (3, 4)})
    "});
}

#[test]
fn numeric_edges() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
        print(-9223372036854775808)
        for i in range(9223372036854775806, 9223372036854775807, 2):
            print(i)
    "});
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
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
        if True:
            match = 1
        print(match)
    "});
}

#[test]
fn branch_local() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
        def f(x: list[int] = []) -> int:
            return len(x)
    "}), @"input.py:1:22: error[unsupported-syntax] default other than a literal constant is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        for i in range(0):
            print(i)
        print(i)
    "}), @"input.py:3:7: error[unresolved-reference] Name `i` used when not defined");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        while False:
            print(1)
        else:
            print(2)
    "}), @"input.py:1:1: error[unsupported-syntax] `else` clause on a loop is not supported");
    // A module value is rejected even where it only receives a method call.
    insta::assert_snapshot!(differential::rejected("__import__('math').floor(1.5)\n"), @"input.py:1:1: error[unsupported-type] `__import__('math')` has type <module 'math'>");
}

#[test]
fn partial_branch_assignment() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
        def print(x: int) -> int:
            return x
        print(1)
    "});
}

#[test]
fn rejects_a_shadowed_range_that_returns_a_str() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def range(n: int) -> str:
            return 'a'
        for i in range(2):
            print(i)
    "}), @"input.py:3:10: error[unsupported-operation] iterating over a `str` is not supported yet");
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
    assert_translation!(indoc! {"
        for i in range(2, -2, -9223372036854775808):
            print(i)
    "});
}

#[test]
fn nested_loops() {
    assert_translation!(indoc! {"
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
    differential::compare_error(
        indoc! {"
            def divide(x: int) -> float:
                print(x)
                return 1 / x
            print(divide(0))
        "},
        "ZeroDivisionError",
    );
    differential::compare_error("print(round(1e999))\n", "OverflowError");
    differential::compare_error(
        indoc! {"
            x = 1
            for i in range(4300):
                x = x * 10
            print(len('ok'))
            print(x)
        "},
        "ValueError",
    );
    differential::compare_error("print(round(1e999 - 1e999))\n", "ValueError");
    differential::compare_error(
        &format!("print(1{} / 1)\n", "0".repeat(400)),
        "OverflowError",
    );
}

// Releases before 3.14 name the operator and operand type in the message.
#[test]
fn zero_division_messages() {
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
        differential::compare_messages(&formatdoc! {"
            zero = 0
            fzero = 0.0
            print({expr})
        "});
    }
}

#[test]
fn promotion() {
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
    assert_translation!(include_str!("fixtures/optional_int_parameters.py"));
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
    assert_translation!(indoc! {"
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
fn unicode() {
    assert_translation!(indoc! {"
        s = 'aé🦀'
        print(len(s))
        print(s[1])
        print(s[-1])
        print(len('e\\u0301'))
    "});
}

#[test]
fn rejects_a_constant_index_past_the_end() {
    insta::assert_snapshot!(differential::rejected("print(''[0])\n"), @r#"
    input.py:1:7: error[index-out-of-bounds] Index 0 is out of bounds for string `Literal[""]` with length 0
    input.py:1:7: error[dynamic-type] `''[0]` has type Unknown
    "#);
}

#[test]
fn string_index_errors() {
    for args in [
        "'', 0",
        "'abc', 3",
        "'abc', -4",
        "'a', 123456789012345678901234",
    ] {
        differential::compare_error(
            &formatdoc! {"
                def at(s: str, i: int) -> str:
                    return s[i]
                print(at({args}))
            "},
            "IndexError",
        );
    }
}

#[test]
fn fstring_fields() {
    assert_translation!(indoc! {r#"
        def show(n: int, x: float, s: str) -> str:
            return f"n={n} x={x} s={s!r} {s!a} {{braces}} {n=} {x = } {s=!s} {s=:}"
        def grow(items: list[int]) -> str:
            items.append(len(items))
            return "+"
        items = [1]
        o: int | None = None
        u: int | str = 'é'
        print(show(7, 1e16, 'café'))
        print(show(-3, -0.0, "it's"))
        print(f"{items}{grow(items)}{items!r} {[1, 'é', None]!a} {(True, 0.5)!s}")
        print(f"{ {'k': 2.5} } {o} {o!r} {o=} {u} {u!r} {u!a} {None} {True}")
        print(f"plain" f" {1 + 2j} " "lit" f'{1000000000000000000000:}')
        print(f"{'nested ' + f'{3}{u!r}'}")
        print(f"")
    "#});
}

#[test]
fn fstring_specs() {
    assert_translation!(indoc! {r#"
        def ints(n: int) -> str:
            return f"{n:,}|{n:_}|{n:_x}|{n:#_b}|{n:#o}|{n:X}|{n:+08}|{n: }|{n:=+12,}|{n:*^9}|{n:e}|{n:.2%}|{n:n}|{n:d}"
        def floats(x: float) -> str:
            return f"{x:.2f}|{x:>10.3e}|{x:+,.1f}|{x:.3%}|{x:g}|{x:.12G}|{x:010}|{x:z.1f}|{x:#.0f}|{x:_}|{x:E}|{x:<9.2}|{x:n}"
        def strs(s: str) -> str:
            return f"{s:*^9}|{s:.2}|{s:>6.3s}|{s:<5}|{s:=<4}|{s!r:>8}|{s!a:^10.4}|"
        def mixed(v: int | str | float, o: int | None) -> str:
            return f"{v:>6}|{v!r:^7}|{o!r:<6}|{o!s:>5}|"
        def cplx(z: complex) -> str:
            return f"{z:>12}|{z:+}|{z: }|{z:.3}|{z:g}|{z:e}|{z:*^20.2f}|{z:n}|{z:z.1f}|{z:#}|{z:,}|{z:<10.0f}|{z:E}|{z:z}|"
        def either(v: int | complex) -> str:
            return f"{v:^10}|{v:.2f}|"
        w = 12
        p = 3
        b = True
        big = 12345678901234567890123
        num: int | float = 2.5
        val: int | str = 7
        print(ints(1234567), ints(-255), ints(0))
        print(f"{big:,} {big:_x} {big:.3e} {65:c} {0x1F600:c} {big:>{w}}")
        print(floats(3.14159), floats(-0.0), floats(2.5), floats(1e22), floats(-1e-7))
        inf = 1e999
        print(floats(inf), floats(inf - inf), floats(123456789.0))
        print(strs("héllo"), strs(""))
        print(f"{b:>5} {b:d} {b:x} {b:.1f} {b!r:>6} {b!s:^7}|")
        print(f"{num:08.3f} {num:+} {val:>4} {val:#x} {val!r:5}|")
        n = 5
        print(f"{n:{'>'}{w}}")
        print(mixed(7, 3), mixed('é', None), mixed(-0.5, 0))
        z = 1 + 2j
        print(f"{z!r:>8}|{z!s:^10}|{z!a:.3}|{2j!r:>5}|{z:^9.1f}|{z:<8}|")
        print(f"{3.14159:{'.'}{p}{'f'}} {'x':{w}} {w=:>5} {p=!r:^5}|")
        print(cplx(1 + 2j), cplx(2.5j), cplx(-1e20 - 1e-5j))
        print(cplx(complex(-0.0, -0.0)), cplx(complex(inf, inf - inf)), cplx(1234567.5 + 0j))
        print(either(3), either(-1.5j), f"{2j:+}")
    "#});
}

// Python 3.11 and 3.12 convert a value after evaluating the fields of its
// spec, and later releases before them.
#[test]
fn fstring_conversion_order() {
    assert_translation!(indoc! {r#"
        def grow(items: list[int]) -> str:
            items.append(len(items))
            return ""
        items = [1]
        print(f"{items!r:{grow(items)}}|{items!s:{grow(items)}>12}|")
    "#});
}

#[test]
fn fstring_format_errors() {
    // Python 3.14 added grouping for the fraction.
    differential::compare_messages(indoc! {"
        x = 1234.5678912
        print(f'{x:,.6_f} {x:_.3,f} {x:.7_e}')
    "});
    differential::compare_messages(indoc! {"
        z = 1234.5678912 + 2j
        print(f'{z:,.6_f} {z:._g}')
    "});
    // Precisions past a float's exact expansion only add zeros.
    differential::compare_messages(indoc! {r#"
        x = 1.5
        tiny = 5e-324
        n = 5
        print(f"{x:.70000f}", f"{tiny:.70000e}", f"{x:.70000g}", f"{n:.70000f}")
        print(f"{tiny:.1100f}", f"{0.1:.800e}")
    "#});
    let huge = format!("1{}", "0".repeat(400));
    for field in [
        "1:.2",
        "'s':d",
        "1.5:x",
        "True:s",
        "[1]:>3",
        "None:>3",
        "1:z",
        "'s':=5",
        "1:,_",
        "1:,c",
        "1114112:c",
        "-1:c",
        "1180591620717411303424:c",
        &format!("{huge}:e"),
        "1:{'99999999999999999999'}",
        "2.5:{'.'}{'99999999999999999999'}",
        "65:\x7f",
        "1:,\x7f",
        "1j:010",
        "1j:0<10",
        "1j:x=10",
        "1j:%",
        "1j:d",
        "1j:s",
        "1j:c",
        "1j:,n",
        "1j:.2147483648f",
        "1j:0.2147483648f",
        // No address space holds these widths.
        "1:4611686018427387904",
        "1:04611686018427387904",
        "'a':4611686018427387904",
        "1.5:4611686018427387904",
        "1j:4611686018427387904",
    ] {
        differential::compare_messages(&formatdoc! {r#"
            print('ok')
            print(f"{{{field}}}")
        "#});
    }
}

#[test]
fn scalar_shadowing() {
    assert_translation!(indoc! {"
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
fn numeric_order() {
    assert_translation!(indoc! {"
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
    assert_translation!(&formatdoc! {"
        x = {huge}
        print(x / x)
        print(-1 / x)
        print(x % -3)
        print(x > 1e308)
    "});
}

#[test]
fn bool_widening() {
    assert_translation!(indoc! {"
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
    assert_translation!(source);
}

#[test]
fn complex_division_by_zero_raises() {
    differential::compare_error("print(1j / 0)\n", "ZeroDivisionError");
}

#[test]
fn rejects_unsupported_python_versions() {
    let rejection = |version| support::rejection("print(1)\n", &["--python-version", version]);
    insta::assert_snapshot!(rejection("3.10"), @"Error: Python 3.10 from --python-version is unsupported; ferropy supports 3.11 to 3.15. Pass --python-version to choose a supported release.");
    insta::assert_snapshot!(rejection("3.16"), @"Error: Python 3.16 from --python-version is unsupported; ferropy supports 3.11 to 3.15. Pass --python-version to choose a supported release.");
}

#[test]
fn control_flow() {
    assert_translation!(indoc! {"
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
fn bubble_sort() {
    assert_translation!(include_str!("fixtures/bubble_sort.py"));
}

#[test]
fn word_count() {
    assert_translation!(include_str!("fixtures/word_count.py"));
}

#[test]
fn list_aliasing() {
    assert_translation!(indoc! {"
        def push(items: list[int], value: int) -> None:
            items.append(value)

        xs = [1, 2]
        ys = xs
        push(ys, 3)
        grid = [xs, [4]]
        grid[0].append(len(xs))
        print(xs, ys, grid)
        ys = [9]
        print(xs, ys)
        flags: list[int] = [True, 2]
        print(flags, flags[0], flags[-1])
        print(xs == [1, 2, 3, 3], [1] == [1.0], (1, 'a') == (1, 'a'))
        print(3 in xs, 7 not in xs, 'b' in 'abc', [4] in grid)
    "});
}

#[test]
fn loop_rebinds_iterable() {
    assert_translation!(indoc! {"
        xs = [1, 2]
        for x in xs:
            xs = [9]
            print(x)
        print(xs)
    "});
}

// A loop reads each number out of the list in place, while the body can
// still change the list.
#[test]
fn list_number_loops() {
    assert_translation!(indoc! {"
        xs: list[float] = [1, 2.5, True]
        for x in xs:
            print(x)
        ys = [1, 2, 3, 4]
        for y in ys:
            print(y, ys.pop())
        zs: list[int] = []
        for z in zs:
            print(z)
        for w in [100000000000000000000, -1]:
            print(w + 1)
    "});
}

#[test]
fn collection_evaluation_order() {
    assert_translation!(indoc! {"
        def grow(items: list[int]) -> int:
            items.append(0)
            return len(items) - 1

        def shrink(items: list[int]) -> int:
            items.pop()
            return 7

        xs: list[int] = [1, 2, 3]
        xs.append(len(xs))
        xs[0] = xs[3]
        xs[grow(xs)] = shrink(xs)
        print(xs)
        counts = {'a': 1}
        counts['a'] += 2
        nested = [[1, 2], [3]]
        nested[0][1] += 10
        print(counts, nested, nested[0].pop(0), nested)
        for x in xs:
            if len(xs) < 6:
                xs.append(x)
        print(xs)
    "});
}

#[test]
fn tuples() {
    assert_translation!(indoc! {"
        def swap(p: tuple[int, str]) -> tuple[str, int]:
            a, b = p
            return (b, a)

        t = swap((1, 'one'))
        print(t, t[0], t[-1], len(t), (1,), ())
        x, y = 1, 2
        x, y = y, x
        print(x, y)
        for a, b in [(1, 'p'), (2, 'q')]:
            print(a, b)
        for c, d in [[3, 4]]:
            print(c + d)
        for e, f in ['ab', 'cd']:
            print(e, f)
    "});
}

#[test]
fn dicts() {
    assert_translation!(indoc! {r"
        d = {1: 'a', True: 'b', 1.0: 'c'}
        print(d)
        ages: dict[str, int] = {}
        ages['x'] = 1
        ages['y'] = 2
        print('x' in ages, 'z' in ages, len(ages), ages.get('z', 0))
        for k in ages:
            print(k)
        for v in ages.values():
            print(v)
        for k in ages.keys():
            print(k)
        print(ages == {'y': 2, 'x': 1})
        print('a b\x1cc'.split(), 'a,b,,c'.split(','))
    "});
}

#[test]
fn collection_errors() {
    differential::compare_error(
        indoc! {"
            xs = [1]
            print(xs[5])
        "},
        "IndexError",
    );
    differential::compare_error(
        indoc! {"
            xs = [1]
            xs[-2] = 0
        "},
        "IndexError",
    );
    differential::compare_error(
        indoc! {"
            xs: list[int] = []
            xs.pop()
        "},
        "IndexError",
    );
    differential::compare_error(
        indoc! {"
            d = {'a': 1}
            print(d['b'])
        "},
        "KeyError",
    );
    differential::compare_error(
        indoc! {"
            d: dict[str, int] = {'a': 1}
            for k in d:
                d[k + 'x'] = 2
        "},
        "RuntimeError",
    );
    differential::compare_error(
        indoc! {"
            xs = [1, 2, 3]
            a, b = xs
            print(a, b)
        "},
        "ValueError",
    );
    differential::compare_error("print('a'.split(''))\n", "ValueError");
}

#[test]
fn rejects_unsupported_collections() {
    insta::assert_snapshot!(differential::rejected("print([1] < [2])\n"), @"input.py:1:7: error[unsupported-operation] comparing `list[int]` with `list[int]` using `<` is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        for c in 'ab':
            print(c)
    "}), @"input.py:1:10: error[unsupported-operation] iterating over a `str` is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs = [1]
        xs.sort()
    "}), @"input.py:2:1: error[unsupported-operation] method `sort` of `list[int]` is not supported");
    // `or` returns an operand, which only a `bool` can represent here.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs = [0, 5]
        x = xs[0] or xs[1]
        print(x)
    "}), @"input.py:2:5: error[unsupported-operation] `or` with a result of type `int` instead of `bool` is not supported");
    // ty 0.0.24 cannot finish inferring an unannotated list that is updated
    // from its own items, and reports a divergent type.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs = [1, 2]
        xs[0] = xs[1]
    "}), @"
    input.py:2:1: error[dynamic-type] `xs[0]` has type Divergent
    input.py:2:9: error[dynamic-type] `xs[1]` has type Divergent
    ");
}

#[test]
fn stale_item_narrowing() {
    // ty keeps a narrowed item type after a call or an alias changes the item.
    assert_translation!(indoc! {"
        def f(items: list[int]) -> None:
            items[0] = 5

        xs: list[int] = [1, 2]
        xs[0] = True
        f(xs)
        print(xs[0])
        ys = xs
        xs[1] = True
        ys[1] = 7
        print(xs[1], not xs[1])
        if xs[0]:
            print('truthy')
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
fn self_containing_list() {
    assert_translation!(indoc! {"
        items: list[object] = [1]
        items.append(items)
        print(items)
    "});
}

#[test]
fn nan_identity() {
    assert_translation!(indoc! {"
        def folded() -> float:
            return 1e308 * 10 - 1e308 * 10

        big = 1e308 * 10
        x = big - big
        y = big - big
        print([x] == [x], [x] == [y], x == x, (x, 1) == (x, 1))
        print(x in [x], x in [y], x in (y, x), x in {x: 1}, y in {x: 1})
        print({x: 'a'}[x], {x: 1} == {x: 1}, {1: x} == {1: x}, {1: x} == {1: y})
        print([abs(x)] == [x], [+x] == [x], [-(-x)] == [x])
        print([folded()] == [folded()], folded() in [1e308 * 10 - 1e308 * 10])
        items: list[float] = []
        for _ in range(2):
            items.append(1e308 * 10 - 1e308 * 10)
        print(items[0] in [items[1]])
        z = complex(x, 1.0)
        print([z] == [z], [z] == [complex(x, 1.0)])
        inf = 1e308 * 10.0
        u = inf - inf
        w = -u
        print([u] == [u], [u] == [inf - inf], [w] == [w], [-w] == [u])
        c = complex(inf, inf) * 0j
        print([c] == [c], [c] == [c + 0j], c in [c], [-c] == [-c])
    "});
}

#[test]
fn self_containing_comparison_raises_recursion_error() {
    differential::compare_error(
        indoc! {"
            a: list[object] = [1]
            a.append(a)
            b: list[object] = [1]
            b.append(b)
            print(a == a, a in [a])
            print(a == b)
        "},
        "RecursionError",
    );
}

// CPython hashes deep keys without a limit, but comparing distinct keys hits
// the recursion limit near depth 1000 on 3.11.
#[test]
fn deep_tuple_keys() {
    assert_translation!(indoc! {"
        def nest(depth: int, k: tuple[object, ...]) -> tuple[object, ...]:
            for _ in range(depth):
                k = (k,)
            return k


        k = nest(10000, ())
        d = {k: 1}
        print(k in d, d[k], len(d))
        e = {nest(500, ()): 2}
        print(nest(500, ()) in e, e[nest(500, ())], nest(499, ()) in e)
        f = {nest(500, ((1,), 2)): 3}
        print(nest(500, ((1,), 2)) in f, nest(500, ((1, 2),)) in f)
    "});
}

#[test]
fn optional_narrowing() {
    assert_translation!(indoc! {"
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
        if items[0] is not None:
            print(items[0] + 1)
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
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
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
    assert_translation!(indoc! {"
        def f(x: bool | None) -> bool | None:
            return x


        def g() -> int | str:
            while True:
                return 1


        def h(flag: bool) -> int | str | None:
            if flag:
                return 1


        d: dict[str, bool] = {'k': True}
        flags: list[bool | None] = [None, False]
        print(f(d.get('k')), f(d.get('z')), f(flags[1]), g(), h(False))
        ys: list[int] | str = [1, 2]
        ys = 'ab'
        print('a' in ys)
    "});
}

#[test]
fn module_global() {
    assert_translation!(indoc! {"
        LIMIT: int | None = None
        ITEMS: list[int] = []


        def limit() -> int:
            if LIMIT is None:
                return -1
            return LIMIT


        def add(n: int) -> None:
            ITEMS.append(n)


        print(limit())
        LIMIT = 5
        add(limit())
        add(2)
        print(ITEMS)
    "});
}

#[test]
fn rejects_call_before_definition() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return g()


        print(f())


        def g() -> int:
            return 99
    "}), @"input.py:2:12: error[possibly-unbound] calling `g` where its `def` may not have run is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        items = [0]


        def index() -> int:
            return later()


        items[index()] = 1


        def later() -> int:
            return 0
    "}), @"input.py:5:12: error[possibly-unbound] calling `later` where its `def` may not have run is not supported");
    // ty rejects a call at the top level before the def.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(g())


        def g() -> int:
            return 99
    "}), @"
    input.py:1:7: error[unresolved-reference] Name `g` used when not defined
    input.py:1:7: error[dynamic-type] `g()` has type Unknown
    ");
    // An effect between `h` and `g` can run `f` and so `h` before `g`
    // exists, though no effect separates `f` from `h`.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return h()


        def h() -> int:
            return g()


        print(f())


        def g() -> int:
            return 1
    "}), @"input.py:6:12: error[possibly-unbound] calling `g` where its `def` may not have run is not supported");
    // A def runs its decorators and defaults, which can call `f` before `g`
    // exists.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return g()


        def deco(fn):
            print(f())
            return fn


        @deco
        def h() -> None:
            pass


        def g() -> int:
            return 1
    "}), @"
    input.py:2:12: error[possibly-unbound] calling `g` where its `def` may not have run is not supported
    input.py:5:5: error[missing-annotation] unannotated return for `deco`
    input.py:5:10: error[missing-annotation] unannotated parameter `fn`
    input.py:11:5: error[unsupported-syntax] decorator is not supported yet
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return g()


        def h(x: int = f()) -> None:
            pass


        def g() -> int:
            return 1
    "}), @"
    input.py:2:12: error[possibly-unbound] calling `g` where its `def` may not have run is not supported
    input.py:5:16: error[unsupported-syntax] default other than a literal constant is not supported yet
    ");
    // Before Python 3.14, a def and an annotated assignment evaluate their
    // annotations.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Annotated


        def f() -> int:
            return g()


        def h(x: Annotated[int, f()]) -> int:
            return x


        def g() -> int:
            return 99
    "}), @"input.py:5:12: error[possibly-unbound] calling `g` where its `def` may not have run is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Annotated


        def f() -> int:
            return g()


        X: Annotated[int, f()] = 1


        def g() -> int:
            return 99
    "}), @"input.py:5:12: error[possibly-unbound] calling `g` where its `def` may not have run is not supported");
}

#[test]
fn forward_call_across_a_constant() {
    assert_translation!(indoc! {"
        def main() -> None:
            print(helper())


        LIMIT = 3
        SCALE: float = -1.5


        def helper() -> int:
            return LIMIT


        main()
        print(SCALE)
    "});
}

#[test]
fn forward_call_across_a_display() {
    assert_translation!(indoc! {"
        def main() -> None:
            print(helper())


        TABLE = [1, 2, (3, 4)]
        NAMES = {'a': [-2, None], 'b': ('x', 1.5)}


        def helper() -> int:
            return 7


        main()
        print(TABLE, NAMES['a'])
    "});
}

#[test]
fn call_after_definition() {
    assert_translation!(indoc! {"
        print('starting')


        def f() -> int:
            return g()


        def g() -> int:
            return 99


        print(f())


        def countdown(n: int) -> int:
            if n:
                return countdown(n - 1)
            return f()


        print(countdown(2))
    "});
}

#[test]
fn global_reads_before_assignment_raise() {
    // A function that reads a global before the module assigns it raises.
    differential::compare_error(
        indoc! {"
            def later() -> int:
                return LATER


            print(1)
            print(later())
            LATER = 2
        "},
        "NameError",
    );
    // Reading a global can raise, so it runs in Python's order.
    differential::compare_error(
        indoc! {"
            def unset() -> bool:
                return LATER is None


            def side() -> int:
                print('side')
                return 1


            def show() -> None:
                print(LATER, side())


            print(1)
            print(unset())
            LATER = 2
        "},
        "NameError",
    );
    differential::compare_error(
        indoc! {"
            def side() -> int:
                print('side')
                return 1


            def show() -> None:
                print(LATER, side())


            show()
            LATER = 2
        "},
        "NameError",
    );
}

// Python looks a global up in the module and then in `builtins`. A
// function reads a global that shares a builtin's name when the module binds
// it before any code that could call the function.
#[test]
fn early_globals_shadow_builtins() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                from helper import abs

                len = 5
                id: int = 7


                def sum(x: int) -> int:
                    return x + 1


                def f() -> int:
                    return len + id + sum(1) + abs(-3)


                print(f())
            "},
        ),
        (
            "helper.py",
            indoc! {"
                def abs(x: int) -> int:
                    return 99
            "},
        ),
    ]);
}

// A function that runs while the module has not bound such a global reads
// the builtin, which the native program cannot.
#[test]
fn rejects_builtin_shadows_that_functions_can_read_unbound() {
    // A branch that did not run.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def no() -> bool:
            return False


        if no():
            len = 5


        def f() -> int:
            return len


        print(f())
    "}), @"input.py:10:12: error[possibly-unbound] reading `len`, which shadows a builtin, in a function that can run before the module binds it is not supported");
    // An import in a branch that did not run.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def no() -> bool:
                    return False


                if no():
                    from helper import abs


                def f() -> int:
                    return abs(-3)


                print(f())
            "},
        ),
        (
            "helper.py",
            indoc! {"
                def abs(x: int) -> int:
                    return 99
            "},
        ),
    ]), @"input.py:10:12: error[possibly-unbound] reading `abs`, which shadows a builtin, in a function that can run before the module binds it is not supported");
    // A call before the assignment or definition.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f() -> int:
            return len + abs(-3)


        print(f())
        len = 5


        def abs(x: int) -> int:
            return 99
    "}), @"input.py:2:12: error[possibly-unbound] reading `len`, which shadows a builtin, in a function that can run before the module binds it is not supported");
    // A deletion after the assignment.
    insta::assert_snapshot!(differential::rejected(indoc! {"
        len = 5


        def f() -> int:
            return len


        del len
        print(f())
    "}), @"input.py:8:1: error[unsupported-syntax] `del` statement is not supported yet");
}

#[test]
fn final_constant() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                from typing import Final

                import limits
                from limits import TAG

                STEP: Final = 3
                LOW: Final[int] = -9223372036854775808
                RATE: Final = 2.5
                HUGE: Final = 1e400
                ON: Final = True
                NAME: Final[str] = 'é'
                WIDE: Final[float] = 1
                BIG: Final = 99999999999999999999
                EITHER: Final[int | str] = 5
                LOOSE: Final[object] = 's'


                def either() -> bool:
                    return isinstance(EITHER, int) and EITHER == 5


                def total(n: int) -> int:
                    t = 0
                    for i in range(n):
                        t += STEP
                    return t


                def scaled() -> float:
                    k: Final = 2
                    return RATE * k


                LATE: Final = 7
                print(total(4), LOW, RATE, HUGE, ON, NAME, WIDE, BIG, LATE)
                print(scaled(), WIDE / 2, NAME + TAG, limits.LIMIT, limits.label())
                DERIVED: Final = STEP * 2
                AFTER: Final = 'after'
                print(DERIVED, AFTER)
                print(either(), isinstance(EITHER, str), LOOSE, isinstance(limits.CHOICE, str))
            "},
        ),
        (
            "limits.py",
            indoc! {"
                from typing import Final

                LIMIT: Final = 10
                TAG: Final = '!'
                CHOICE: Final[int | str] = 'c'


                def label() -> str:
                    return TAG + TAG
            "},
        ),
    ]);
}

#[test]
fn final_names_bound_after_their_readers_stay_module_state() {
    // A `Final` name bound after code that reads it stays module state.
    differential::compare_error(
        indoc! {"
            from typing import Final


            def later() -> int:
                return LATER


            print(later())
            LATER: Final = 2
        "},
        "NameError",
    );
}

// The entry imports `left` and `right`, which both import `config`, so
// `config` runs once, first.
#[test]
fn diamond() {
    assert_translation!(Program::fixture("diamond", "input.py"));
}

#[test]
fn package() {
    assert_translation!(Program::fixture("package", "input.py"));
}

// A `bool` that reaches an `int` parameter from another module, by an
// alias or through the module, keeps its kind.
#[test]
fn imported_bool_arguments() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                import shapes
                from shapes import show as display
                from shapes import twice

                print(display(True), shapes.twice(False), twice(4))
            "},
        ),
        (
            "shapes.py",
            indoc! {r#"
                def show(x: int) -> str:
                    return f"{x!r} {x + 1}"


                def twice(n: int) -> str:
                    return f"{n!r} {n * 2}"
            "#},
        ),
    ]);
}

const LATE: (&str, &str) = (
    "late.py",
    indoc! {"
        VALUE = 1


        def double(n: int) -> int:
            return n * 2
    "},
);

// A module that a function reads must be imported when the read runs. An
// import before any code that can call the module's functions needs no check.
#[test]
fn late_import() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                import early


                def total() -> int:
                    return early.BASE + late.VALUE + late.double(2) + double(1)


                print(early.BASE)
                import late
                from late import double

                print(total())
            "},
        ),
        ("early.py", "BASE = 100\n"),
        LATE,
    ]);
}

#[test]
fn reads_before_the_import_raise() {
    for (entry, name) in [
        (
            indoc! {"
                def f() -> int:
                    return late.VALUE
            "},
            "late",
        ),
        (
            indoc! {"
                def f() -> int:
                    return late.double(1)
            "},
            "late",
        ),
        (
            indoc! {"
                def f() -> int:
                    return double(1)
            "},
            "double",
        ),
    ] {
        let entry = formatdoc! {"
            {entry}

            print(f())
            import late
            from late import double
        "};
        differential::compare_program_message(
            [("input.py", entry.as_str()), LATE],
            &format!("NameError: name '{name}' is not defined"),
        );
    }
    // A module that another module imports checks its own imports too.
    differential::compare_program_message(
        [
            ("input.py", "import reader\n"),
            (
                "reader.py",
                indoc! {"
                    def f() -> int:
                        return late.VALUE


                    print(f())
                    import late
                "},
            ),
            LATE,
        ],
        "NameError: name 'late' is not defined",
    );
}

const HELPER: (&str, &str) = (
    "helper.py",
    indoc! {r#"
        print("helper runs")
        VALUE = 10


        def double(n: int) -> int:
            return n * 2
    "#},
);

// An import in a block or function runs the module's code on the first
// import that executes, and binds its names in the scope that runs it.
#[test]
fn block_imports() {
    assert_translation!([
        (
            "input.py",
            indoc! {r#"
                def local(n: int) -> int:
                    import helper
                    from helper import VALUE, double
                    return helper.double(n) + double(VALUE)


                def later() -> int:
                    return helper.VALUE


                def maybe(flag: bool) -> int:
                    if flag:
                        from helper import double as twice
                        return twice(1)
                    return 0


                def tool() -> int:
                    from pkg.tools import triple
                    return triple(2)


                print("start", maybe(False))
                for i in range(3):
                    import helper
                    print(i, helper.VALUE)
                print(local(1), later(), maybe(True))

                if __name__ == "__main__":
                    import pkg.tools
                    print(pkg.tools.triple(1), tool())
            "#},
        ),
        HELPER,
        ("pkg/__init__.py", "print('pkg runs')\n"),
        (
            "pkg/tools.py",
            indoc! {"
                def triple(n: int) -> int:
                    import helper
                    return n * 3 + helper.VALUE - 10
            "},
        ),
    ]);
}

#[test]
fn skipped_block_imports_leave_the_module_unbound() {
    // A function reads a module that only a branch the program skips imports.
    differential::compare_program_message(
        [
            (
                "input.py",
                indoc! {"
                    def flag() -> bool:
                        return False


                    def read() -> int:
                        return helper.VALUE


                    if flag():
                        import helper
                    print(read())
                "},
            ),
            HELPER,
        ],
        "NameError: name 'helper' is not defined",
    );
}

#[test]
fn rejects_unbound_reads_and_unsupported_block_imports() {
    // A module-level read needs an import on every path before it, and so
    // does a read in the function that imports.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                def f() -> int:
                    if flag():
                        import helper
                    return helper.VALUE


                def g() -> int:
                    if flag():
                        from helper import double
                    return double(1)


                if flag():
                    import helper
                print(helper.VALUE)
            "},
        ),
        HELPER,
    ]), @"
    input.py:8:12: error[possibly-unbound] reading `helper` before every path assigns it is not supported
    input.py:14:12: error[possibly-unbound] reading `double` before every path assigns it is not supported
    input.py:19:7: error[possibly-unbound] reading `helper` before every path assigns it is not supported
    ");
    // A call needs one function, whichever import ran.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    from helper import double as g
                else:
                    from other import g
                print(g(1))
            "},
        ),
        HELPER,
        ("other.py", indoc! {"
            def g(n: int) -> int:
                return n
        "}),
    ]), @"input.py:9:7: error[unsupported-operation] calling `g`, which imports bind to different functions is not supported");
    // The gate rejects a module the program cannot include, but accepts an
    // import cycle that an import in a function closes.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {r#"
                import a

                print(a.f())
                if __name__ == "__main__":
                    import doctest
                    doctest.testmod()
            "#},
        ),
        (
            "a.py",
            indoc! {"
                def f() -> int:
                    import b
                    return b.X
            "},
        ),
        ("b.py", indoc! {"
            import a

            X = 1
        "}),
    ]), @"input.py:5:12: error[unsupported-syntax] importing `doctest` from outside the source root is not supported yet");
}

// A module binds a name in a block only on some paths, and a package has a
// submodule attribute only once some import of the submodule finishes.
#[test]
fn rejects_reads_of_names_a_module_may_not_bind() {
    const BLOCK: (&str, &str) = (
        "block.py",
        indoc! {"
            def flag() -> bool:
                return False


            if flag():
                from helper import double
        "},
    );
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import block
                import pkg
                from block import double


                def load() -> None:
                    import pkg.sub


                print(block.double(1), pkg.sub.X)
            "},
        ),
        BLOCK,
        HELPER,
        ("pkg/__init__.py", ""),
        ("pkg/sub.py", "X = 1\n"),
    ]), @"
    input.py:3:19: error[unsupported-operation] importing `double`, which `block` binds in a block is not supported
    input.py:10:7: error[unsupported-operation] calling `double`, which `block` binds in a block is not supported
    ");
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import pkg


                def load() -> None:
                    import pkg.sub


                print(pkg.sub.X)
            "},
        ),
        ("pkg/__init__.py", ""),
        ("pkg/sub.py", "X = 1\n"),
    ]), @"input.py:8:7: error[possibly-unbound] reading submodule `pkg.sub` before every path imports it is not supported");
    // A call of a name that a rejected statement imports is not reported again.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    x = 1
                if x > 0:
                    import helper
                    from helper import double
                print(double(1), helper.VALUE)
            "},
        ),
        HELPER,
    ]), @"input.py:7:4: error[possibly-unbound] reading `x` before every path assigns it is not supported");
}

// What a module path or an imported name refers to can depend on which
// imports ran.
#[test]
fn rejects_names_whose_target_depends_on_the_path() {
    // A module that rebinds a function in a block may call either one.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import rebind
                from rebind import double as twice

                print(rebind.double(1), twice(1))
            "},
        ),
        (
            "rebind.py",
            indoc! {"
                from helper import double


                def flag() -> bool:
                    return False


                if flag():
                    from other import double
            "},
        ),
        HELPER,
        ("other.py", indoc! {"
            def double(n: int) -> int:
                return n
        "}),
    ]), @"
    input.py:2:20: error[unsupported-type] `double` has type (def double(n: int) -> int) | (def double(n: int) -> int)
    input.py:4:7: error[unsupported-operation] calling `double`, which `rebind` binds in a block is not supported
    ");
    // An import of `pkg.core` sets the attribute on the package, not on the
    // module that an aliased import binds to `pkg`. A module that another
    // imports in a block is not its submodule.
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import util as pkg
                import pkg.core as c
                import lazy


                def read() -> int:
                    return pkg.core.X


                def load() -> None:
                    import util.core


                print(read(), c.X, lazy.helper.VALUE)
            "},
        ),
        (
            "lazy.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    import helper
            "},
        ),
        HELPER,
        ("util/__init__.py", ""),
        ("util/core.py", "X = 2\n"),
        ("pkg/__init__.py", ""),
        ("pkg/core.py", "X = 1\n"),
    ]), @"
    input.py:7:12: error[possibly-unbound] reading submodule `pkg.core` before every path imports it is not supported
    input.py:14:20: error[possibly-unbound] reading `lazy.helper` before every path of `lazy` binds it is not supported
    ");
    // A function imported from outside the source root has no path to call.
    insta::assert_snapshot!(differential::rejected([(
        "input.py",
        indoc! {"
            from typing import is_typeddict

            print(is_typeddict(1))
        "},
    )]), @"input.py:3:7: error[unsupported-operation] calling `is_typeddict`, which this module does not define is not supported");
}

// `TYPE_CHECKING` is `False` at runtime, so a module that only imports
// under it never runs, and an unused import of it changes nothing.
#[test]
fn imports_under_type_checking_like_cpython() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                    from typing import TYPE_CHECKING

                    import quiet

                    if TYPE_CHECKING:
                        from typing import Any

                        from loud import VALUE


                    def checking() -> int:
                        if TYPE_CHECKING:
                            import loud
                        return 1


                    print(checking(), quiet.ANSWER)
                "},
        ),
        (
            "quiet.py",
            "from typing import TYPE_CHECKING\n\nANSWER = 42\n",
        ),
        ("loud.py", "print(\"loud ran\")\nVALUE = 1\n"),
    ]);
}

// ty types `TYPE_CHECKING` as `True` wherever its value flows and drops the
// code that runs when it is `False`, so only the test of an `if` that only
// imports names bound nowhere else may read it.
#[test]
fn rejects_reading_type_checking() {
    let errors = differential::rejected([
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING
                from typing import TYPE_CHECKING as CHECKING

                x = 1
                if not TYPE_CHECKING:
                    x = 2
                if TYPE_CHECKING:
                    import helper
                else:
                    x = 3
                y = TYPE_CHECKING
                if TYPE_CHECKING:
                    from helper import x


                def checking() -> bool:
                    return TYPE_CHECKING


                print(x, y, checking())
            "},
        ),
        ("helper.py", "x = 1\n"),
    ]);
    let reading = "error[unsupported-syntax] reading `TYPE_CHECKING` other than in the test of an `if` that only imports is not supported";
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:2:20: error[unsupported-syntax] importing `TYPE_CHECKING` under another name is not supported".to_owned(),
            format!("input.py:5:8: {reading}"),
            format!("input.py:7:4: {reading}"),
            format!("input.py:11:5: {reading}"),
            "input.py:12:4: error[unsupported-syntax] an `if TYPE_CHECKING:` that imports a name bound elsewhere is not supported".to_owned(),
            format!("input.py:17:12: {reading}"),
        ],
        "{errors}"
    );
    // ty takes any name `TYPE_CHECKING` as `True`, whatever binds it.
    let errors = differential::rejected([(
        "input.py",
        "TYPE_CHECKING = False\nx = 1\nwhile TYPE_CHECKING:\n    x = 2\nprint(x)\n",
    )]);
    assert_eq!(errors.trim_end(), format!("input.py:3:7: {reading}"));
    // A builtin or a second block binds the name when the block does not
    // run.
    let errors = differential::rejected([
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING

                if TYPE_CHECKING:
                    from helper import abs
                if TYPE_CHECKING:
                    from helper import x
                if TYPE_CHECKING:
                    from helper import x


                def f() -> int:
                    return abs(-3)


                print(f())
            "},
        ),
        (
            "helper.py",
            "x = 1\n\n\ndef abs(n: int) -> int:\n    return n\n",
        ),
    ]);
    let rebinds = "error[unsupported-syntax] an `if TYPE_CHECKING:` that imports a name bound elsewhere is not supported";
    let mut expected = [3, 5, 7]
        .map(|line| format!("input.py:{line}:4: {rebinds}"))
        .to_vec();
    // The function can read the builtin, since the block never runs.
    expected.push("input.py:12:12: error[possibly-unbound] reading `abs`, which shadows a builtin, in a function that can run before the module binds it is not supported".to_owned());
    assert_eq!(errors.lines().collect::<Vec<_>>(), expected, "{errors}");
}

#[test]
fn rejects_cycles_and_imports_across_files_in_one_report() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import json
                import a
                import helper
            "},
        ),
        ("a.py", indoc! {"
            import b

            X = 1
        "}),
        // The second import of `a` closes the same cycle.
        (
            "b.py",
            indoc! {"
                from a import X
                import a

                print(X, a.X)
            "},
        ),
        (
            "helper.py",
            indoc! {"
                import os
                import input


                def f() -> int:
                    import a
                    return 1
            "},
        ),
    ]), @"
    b.py:1:15: error[import-cycle] import cycle (`a` -> `b` -> `a`) is not supported
    helper.py:1:8: error[unsupported-syntax] importing `os` from outside the source root is not supported yet
    helper.py:2:8: error[unsupported-syntax] importing the entry module is not supported
    input.py:1:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet
    ");
}

// ty reports an import that rebinds a function as an invalid assignment, but
// accepts a function that rebinds an imported name.
#[test]
fn rejects_functions_that_share_a_name_with_an_import() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                from util import double
                import util as tools


                def double(n: int) -> int:
                    return n + n


                def tools() -> int:
                    return 0


                print(double(2))
            "},
        ),
        (
            "util.py",
            indoc! {"
                def double(n: int) -> int:
                    return n * 2
            "},
        ),
    ]), @"
    input.py:5:5: error[unsupported-syntax] function `double` with the name of an import is not supported
    input.py:9:5: error[unsupported-syntax] function `tools` with the name of an import is not supported
    ");
}

// ty types a module's importers against its stub, so a stub in the source
// root is rejected wherever an import reaches it.
#[test]
fn rejects_first_party_stubs() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {"
                import util
                from pkg import core
                import typed.mod

                print(util.double(2), core.STEP, typed.mod.STEP)
            "},
        ),
        (
            "util.py",
            indoc! {"
                def double(n: int) -> int:
                    return n * 2
            "},
        ),
        ("util.pyi", "def double(n: int) -> int: ...\n"),
        ("pkg/__init__.py", ""),
        ("pkg/core.py", "STEP = 1\n"),
        ("pkg/core.pyi", "STEP: int\n"),
        // A package's stub is reached through its submodule.
        ("typed/__init__.py", ""),
        ("typed/__init__.pyi", ""),
        // The package's stub hides its submodules, so ferropy does not load them.
        ("typed/mod.py", indoc! {"
            from . import missing

            STEP = 2
        "}),
    ]), @"
    input.py:1:8: error[unsupported-syntax] importing `util` from a stub file is not supported
    input.py:2:17: error[unsupported-syntax] importing `pkg.core` from a stub file is not supported
    input.py:3:8: error[unsupported-syntax] importing `typed` from a stub file is not supported
    ");
}

// `build` names the binary after the input in the working directory, and
// `run` exits with the program's status.
#[test]
fn build_and_run_commands() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    let ferropy = |command: &str, source: &str| {
        fs::write(dir.join("app.py"), source).unwrap();
        let mut ferropy = differential::ferropy(&dir, command);
        ferropy.args(["app.py", "--", "extra"]).output().unwrap()
    };

    let output = ferropy("run", "print(1 // 0)\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("ZeroDivisionError:"), "{error}");
    let binary = dir.join(support::exe("app"));
    assert!(!binary.exists());

    // Only `run` takes program arguments.
    let output = ferropy("build", "print(6 * 7)\n");
    assert!(
        !output.status.success() && String::from_utf8(output.stderr).unwrap().contains("Usage:"),
    );
    let mut build = support::ferropy(&dir);
    build.arg("app.py");
    if !native::optimized() {
        build.arg("--debug");
    }
    let output = build.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(binary).output().unwrap();
    assert_eq!(output.stdout, support::text_mode("42\n").as_bytes());

    // Like cp, an existing directory receives the binary under its name.
    fs::create_dir(dir.join("bin")).unwrap();
    let output = build.args(["-o", "bin"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(dir.join("bin").join(support::exe("app")))
        .output()
        .unwrap();
    assert_eq!(output.stdout, support::text_mode("42\n").as_bytes());
}

// Distinct sources with the same stem make the race observable without
// changing a file while a build reads it. Both write .ferropy/app/src/main.rs.
#[test]
fn concurrent_builds_keep_their_own_outputs() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    let builds = [("app.py", "first"), ("app", "second")].map(|(input, name)| {
        fs::write(dir.join(input), format!("print('{name}')\n")).unwrap();
        let output = dir.join(support::exe(name));
        let build = differential::ferropy(&dir, "build")
            .args([input, "-o"])
            .arg(&output)
            .spawn()
            .unwrap();
        (build, output, name)
    });
    for (mut build, output, name) in builds {
        assert!(build.wait().unwrap().success());
        assert_eq!(
            support::stdout(&mut Command::new(output)),
            support::text_mode(&format!("{name}\n"))
        );
    }
}

// `check` writes the package a build compiles, so it waits for a build of
// the same program and says so. The test holds the build's lock itself, so
// it names the lock file the build uses.
#[test]
fn check_waits_for_a_build_of_its_program() {
    let dir = support::test_dir();
    fs::write(dir.join("app.py"), "print(42)\n").unwrap();
    let package = dir.join(".ferropy").join("app");
    fs::create_dir_all(&package).unwrap();
    let lock = File::create(package.join(".ferropy.lock")).unwrap();
    lock.lock().unwrap();
    let mut check = differential::ferropy(&dir, "check")
        .arg("app.py")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(check.stderr.take().unwrap());
    let mut line = String::new();
    stderr.read_line(&mut line).unwrap();
    assert_eq!(line.trim_end(), "waiting for another build of app");
    assert!(!package.join("src").exists());
    drop(lock);
    let mut rest = String::new();
    stderr.read_to_string(&mut rest).unwrap();
    assert!(check.wait().unwrap().success(), "{rest}");
    assert!(package.join("src").join("main.rs").exists());
}

// `-o` into a missing directory fails before writing anything there.
#[test]
fn build_rejects_a_missing_output_directory() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    fs::write(dir.join("app.py"), "print(42)\n").unwrap();
    let output = differential::ferropy(&dir, "build")
        .args(["-o", "missing/app", "app.py"])
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        !output.status.success() && error.contains("the directory missing does not exist"),
        "{error}"
    );
    assert!(!dir.join("missing").exists());
}

// A package directory runs as its `__main__.py`, which imports the modules
// beside it as `python app/` does, and its binary is named after the
// directory.
#[test]
fn package_directory_builds_its_main_module() {
    const MAIN: &str = indoc! {"
        import helper

        print(helper.double(21), __name__)
    "};
    let dir = support::test_dir();
    fs::create_dir_all(dir.join("app")).unwrap();
    fs::create_dir(dir.join("bin")).unwrap();
    fs::write(dir.join("app/__main__.py"), MAIN).unwrap();
    fs::write(
        dir.join("app/helper.py"),
        indoc! {"
            def double(n: int) -> int:
                return n * 2
        "},
    )
    .unwrap();
    support::lock(&dir.join("app"), "app");

    // The default output `./app` is the package itself, except on Windows,
    // where the binary is `app.exe`.
    let output = differential::ferropy(&dir, "build")
        .arg("app")
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    if cfg!(windows) {
        assert!(output.status.success(), "{error}");
    } else {
        assert!(
            !output.status.success() && error.contains("would replace the input"),
            "{error}"
        );
    }

    let binary = dir.join("bin").join(support::exe("app"));
    for version in RELEASES {
        let output = differential::ferropy(&dir.join("bin"), "build")
            .args(["--python-version", version, "../app/"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let python = differential::cpython(version, &dir.join("app"));
        let native = Command::new(&binary).output().unwrap();
        assert!(python.status.success() && native.status.success());
        assert_eq!(
            native.stdout,
            support::text_mode("42 __main__\n").as_bytes(),
            "{version}"
        );
        assert_eq!(native.stdout, python.stdout, "{version}");
    }
    assert!(dir.join("app/.ferropy/app/src/main.rs").exists());

    // The entry is the input too.
    let output = differential::ferropy(&dir, "build")
        .args(["app", "-o", "app/__main__.py"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        fs::read(dir.join("app/__main__.py")).unwrap(),
        MAIN.as_bytes()
    );
}
