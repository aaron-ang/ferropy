//! `bytes` literals, operators and items.

use indoc::{formatdoc, indoc};

use crate::differential;

#[test]
fn contents() {
    differential::compare(indoc! {r#"
        empty = b""
        data = b"abc\x00\xff'\n\t\\"
        print(empty, data, [data], (b"it's",), {b"\"'": 1})
        print(repr(data), str(data), f"{data} {data!r} {data!s} {data=}")
        print(len(empty), len(data), not empty, not data)
        if data:
            print("contents")
        print(data[0], data[-1], data[True])
        print(data[1:3], data[::-1], data[:], data[5:2], data[10:])
        print(b"ab" b"cd", rb"\n", b"""x
        y""")
    "#});
}

#[test]
fn operators() {
    differential::compare(indoc! {r#"
        a = b"abc"
        b = b"abd"
        print(a == b, a != b, a < b, a <= a, a > b, b >= a, b"" < a, b"ab" < a, b"\xff" > a)
        print(a == b"abc", [a] == [b"abc"], (a, 1) < (b, 0))
        print(a + b, a + b"", b"" + a, a * 2, 3 * b, a * 0, a * -1, a * True)
        c = a
        a += b"!"
        a *= 2
        print(a, c)
        print(97 in a, 0 in a, b"bc" in a, b"" in a, b"cb" in a, b"abc!abc!a" in a, True in a)
        print(98 not in a, b"zz" not in a)
    "#});
}

#[test]
fn items() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterable


        def total(values: Iterable[int]) -> int:
            n = 0
            for value in values:
                n += value
            return n


        def every(*values: int) -> list[int]:
            return list_of(values)


        def list_of(values: tuple[int, ...]) -> list[int]:
            return [value for value in values]


        data = b"\x01\x02\xff"
        for byte in data:
            print(byte, byte + 1)
        print([byte * 2 for byte in data], {byte for byte in b"\x07\x07"})
        print({byte: byte > 1 for byte in data}, total(data))
        first, second, third = data
        print(first, second, third)
        head, *tail = data
        print(head, tail)
        print([*data, 0], (*data,), every(*data))
        print(sorted(data, reverse=True), min(data), max(data), max(b"ab", b"b"))
        print(sorted([b"b", b"a", b"ab"]), min([b"b", b"a"]))
        print(set(data) == {1, 2, 255}, frozenset(data) == {1, 2, 255})
    "#});
}

#[test]
fn values() {
    differential::compare(indoc! {r#"
        def show(value: bytes | str | int | None = b"default") -> str:
            if isinstance(value, bytes):
                return "bytes of " + str(len(value))
            if isinstance(value, str):
                return "text"
            return repr(value)


        def first(data: bytes | None) -> int:
            return -1 if data is None else data[0]


        print(show(), show(b"ab"), show("ab"), show(3), show(None))
        print(first(None), first(b"z"))
        counts: dict[bytes, int] = {}
        for word in [b"a", b"b", b"a"]:
            counts[word] = (counts[word] if word in counts else 0) + 1
        print(counts, counts[b"a"])
        mixed: dict[bytes | str, int] = {b"a": 1, "a": 2}
        print(mixed, len(mixed), hash(b"ab") == hash(b"a" + b"b"))
        values: list[bytes | int] = [b"x", 1]
        print(values, values[0] == b"x", values[1] == b"x", isinstance(values[0], (str, bytes)))
        print(f"{b'x'!a:>6}|")
    "#});
}

#[test]
fn errors() {
    for expression in [
        "data[3]",
        "data[-4]",
        "256 in data",
        "-1 in data",
        "10**30 in data",
        "data * 10**30",
        "data * (2**62)",
    ] {
        differential::compare_error(&formatdoc! {"
            def run(data: bytes) -> None:
                print({expression})

            print('ok')
            run(b'abc')
        "});
    }
    differential::compare_error(indoc! {"
        def pair(data: bytes) -> int:
            first, second = data
            return first + second

        print(pair(b'ab'))
        print(pair(b'abc'))
    "});
    differential::compare_error(indoc! {"
        def lowest(items: list[bytes | str]) -> bytes | str:
            for item in items:
                if item == 'a':
                    return item
            return min(items)

        print(lowest(['a', b'a']))
        print(lowest([b'a', 'b']))
    "});
}

#[test]
fn rejects_unsupported_methods() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        data = b'ab'
        print(data.decode())
        print(b'%d' % 1)
        print(bytes(3))
        print(data == 'ab')
    "}), @r#"
    input.py:2:7: error[unsupported-operation] method `decode` of `Literal[b"ab"]` is not supported
    input.py:3:7: error[unsupported-operation] `%` between `Literal[b"%d"]` and `Literal[1]` is not supported
    input.py:4:7: error[unsupported-operation] builtin `bytes` is not supported yet
    input.py:5:7: error[unsupported-operation] comparing `Literal[b"ab"]` with `Literal["ab"]` using `==` is not supported
    "#);
}

#[test]
fn functions_rebind_global_bytes() {
    differential::compare(indoc! {"
        data = b'ab'
        size = 2

        def grow(part: bytes) -> None:
            global data
            data += part
            data *= size

        grow(b'c')
        print(data, len(data))
        grow(data)
        print(data, len(data))
    "});
}

#[test]
fn rejects_counts_that_become_sequences_around_try() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def text(k: int) -> None:
            w = k
            try:
                if k > 5:
                    w = k
                else:
                    w *= b'ab'
                    return
            finally:
                print(w)

        def items(k: int) -> None:
            w = k
            try:
                if k > 5:
                    w = k
                else:
                    w *= [1]
                    return
            finally:
                print(w)

        text(2)
        items(2)
    "}), @"
    input.py:10:15: error[unsupported-syntax] reading `w` where a `try` statement that ends early can leave another type is not supported yet
    input.py:21:15: error[unsupported-syntax] reading `w` where a `try` statement that ends early can leave another type is not supported yet
    ");
}
