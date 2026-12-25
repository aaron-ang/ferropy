use indoc::{formatdoc, indoc};

use crate::differential::{self, assert_translation};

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
fn unicode() {
    differential::compare(indoc! {"
        s = 'aé🦀'
        print(len(s))
        print(s[1])
        print(s[-1])
        print(len('e\\u0301'))
    "});
}

#[test]
fn string_iteration() {
    differential::compare(indoc! {r#"
        def empty() -> str:
            return ""

        def word() -> str:
            print("word")
            return "héllo"

        def backwards() -> str:
            out = ""
            for c in s:
                out = c + out
            return out

        def count(s: str) -> int:
            n = 0
            for c in s:
                if c == "l":
                    continue
                if c == "o":
                    break
                n += 1
            return n

        s = "ab"
        for c in s:
            s = s + c
            print(c, s)
        for c in word():
            print(c)
        for c in empty():
            print("never")
        print(count("helloworld"))
        xs = ["x", "y"]
        for xs[0] in "pq":
            print(xs)
        last: str | None = None
        for last in "mn":
            pass
        print(last)
        for ch in "a😀b":
            print(ch, len(ch))
        for i in range(2):
            for ch in "xy":
                print(i, ch)
        for (a,) in "xy":
            print(a)
        y: int | str = 3
        for y in "pq":
            pass
        print(y)
        print(backwards())
        for c in s + "!":
            print(c)
        print([c + c for c in word()])
        print({c: i for i in range(2) for c in "aba"})
        for c in (d + "!" for d in "xy"):
            print(c)
        letters = set("abca")
        letters.update("bd")
        print(len(letters), len({c for c in "xyx"}), "b" in frozenset("abc"))
    "#});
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
    differential::compare(indoc! {r#"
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
fn constant_fstring_specs_are_literals() {
    assert_translation!(indoc! {r#"
        def show(n: int, x: float, s: str) -> str:
            return f"{n:,} {x:.2f} {s:>5}"


        print(show(1234, 0.5, 'a'))
    "#});
}

#[test]
fn fstring_specs() {
    differential::compare(indoc! {r#"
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
    differential::compare(indoc! {r#"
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
