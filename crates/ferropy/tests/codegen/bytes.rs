//! `bytes` literals, operators and items.

use indoc::{formatdoc, indoc};

use crate::{differential, support::Program};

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
    let cases: Vec<String> = [
        "data[3]",
        "data[-4]",
        "256 in data",
        "-1 in data",
        "10**30 in data",
        "data * 10**30",
        "data * (2**62)",
    ]
    .into_iter()
    .map(|expression| {
        formatdoc! {"
            def run(data: bytes) -> None:
                print({expression})

            print('ok')
            run(b'abc')
        "}
    })
    .collect();
    differential::compare_errors(&cases);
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
        print(b'%d' % 1)
        print(data == 'ab')
        print(data.maketrans(b'a', b'b'))
        print(data.decode('utf-16'))
        print(data.decode(errors='surrogateescape'))
        print(bytes.upper(data))

        def convert(encoding: str, text: bytes | str) -> None:
            print(data.decode(encoding), 'ab'.encode(errors=encoding), bytes('ab', encoding))
            print(text.upper())
    "}), @r#"
    input.py:2:7: error[unsupported-operation] `%` between `Literal[b"%d"]` and `Literal[1]` is not supported
    input.py:3:7: error[unsupported-operation] comparing `Literal[b"ab"]` with `Literal["ab"]` using `==` is not supported
    input.py:4:7: error[unsupported-operation] method `maketrans` of `Literal[b"ab"]` is not supported
    input.py:5:7: error[unsupported-operation] encoding `utf-16` is not supported
    input.py:6:7: error[unsupported-operation] error handler `surrogateescape` is not supported
    input.py:7:7: error[unsupported-operation] method `upper` of `<class 'bytes'>` is not supported
    input.py:10:11: error[unsupported-operation] an `encoding` argument that is not a string literal is not supported
    input.py:10:34: error[unsupported-operation] an `errors` argument that is not a string literal is not supported
    input.py:10:64: error[unsupported-operation] an `encoding` argument that is not a string literal is not supported
    input.py:11:11: error[unsupported-operation] method `upper` of `bytes | str` is not supported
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

#[test]
fn methods() {
    differential::compare(indoc! {r#"
        def show(data: bytes) -> None:
            print(data.upper(), data.lower(), data.swapcase(), data.capitalize(), data.title())
            print(data.isalnum(), data.isalpha(), data.isascii(), data.isdigit(), data.isspace())
            print(data.islower(), data.isupper(), data.istitle())
            print(data.strip(), data.lstrip(), data.rstrip(), data.strip(None), data.strip(b"a H"), data.strip(b""))
            print(data.split(), data.split(None, 1), data.split(None, 0), data.split(b" "), data.split(b"l", 1), data.split(sep=b"o"))
            print(data.rsplit(), data.rsplit(None, 1), data.rsplit(None, 0), data.rsplit(b" "), data.rsplit(b"l", 1), data.rsplit(maxsplit=2))
            print(data.splitlines(), data.splitlines(True), data.splitlines(keepends=True))
            print(data.partition(b" "), data.rpartition(b" "), data.partition(b"zz"), data.rpartition(b"zz"))
            for width in range(-1, 12):
                print(data.center(width), data.ljust(width, b"*"), data.rjust(width, b"-"), data.zfill(width), data.center(width, b"."))
            print(data.expandtabs(), data.expandtabs(4), data.expandtabs(0), data.expandtabs(tabsize=-3))
            print(data.hex(), data.hex(":"), data.hex(b"-", 2), data.hex("_", -3), data.hex(sep=".", bytes_per_sep=0), data.hex(bytes_per_sep=2))
            print(data.replace(b"l", b"LL"), data.replace(b"l", b"", 1), data.replace(b"", b"-"), data.replace(b"", b"-", 2), data.replace(b"l", b"x", 0), data.replace(b"ll", b"", -5))
            print(data.removeprefix(b"He"), data.removesuffix(b"\n"), data.removeprefix(b"zz"), data.removesuffix(b""))
            print(data.translate(None, b"l"), data.translate(bytes.maketrans(b"lo", b"01")), data.translate(None, delete=b"eo"))

        for d in (b"Hello World", b"", b"  a b\t c \n", b"+12", b"-7", b"12", b"abc", b"ABC", b"\xff\x00", b"a\r\nb\rc\n\nd", b"\x0b\x0c \x1c", b"x\ty\n\tz", b"Ab Cd1e", b"1a", b"HELLO", b"it's Ab"):
            show(d)
    "#});
}

#[test]
fn searches() {
    differential::compare(indoc! {r#"
        data = b"banana\x00"
        for start in [None, -20, -3, 0, 2, 6, 7, 8, 10**30, -10**30]:
            for end in [None, -20, -3, 0, 2, 6, 7, 8, 10**30, -10**30]:
                print(data.find(b"an", start, end), data.rfind(b"an", start, end), data.count(b"an", start, end), data.count(b"", start, end), data.find(b"", start, end), data.rfind(b"", start, end), data.startswith(b"", start, end), data.endswith(b"", start, end), data.startswith(b"na", start, end), data.endswith((b"x", b"na"), start, end))
        print(data.find(0), data.find(97), data.rfind(97), data.count(97), data.find(True), data.index(110), data.rindex(b"n"), data.count(b"ana"), data.rfind(b"anan"))
        print(data.startswith((b"q", b"ba")), data.startswith(()), data.endswith(b"\x00"))
        print(b"aaa".rsplit(b"aa"), b"aaa".split(b"aa"), b"aaa".rpartition(b"aa"), b"aaa".partition(b"aa"), b"aaaa".replace(b"aa", b"b"))
    "#});
}

#[test]
fn joins_and_constructs() {
    differential::compare(indoc! {r#"
        print(b", ".join([b"a", b"b"]), b"".join([]), b"-".join((b"x",)), b"-".join(p.upper() for p in [b"a", b"b"]), b"+".join({b"k": 1}), b"/".join({b"k": 1, b"l": 2}.keys()))
        print(bytes(), bytes(3), bytes(0), bytes(True), bytes(b"abc"), bytes([1, 2, 255]), bytes((0, True)), bytes(range(5)), bytes(i * 2 for i in range(4)), bytes({7}), bytes({1: 2}), bytes({1: 2}.values()))
        print(bytes("héllo", "utf-8"), bytes("héllo", "latin-1"), bytes("hé", "ascii", "replace"), bytes("hé", encoding="ascii", errors="ignore"), bytes("hé", errors="backslashreplace", encoding="ascii"))
        print(bytes.fromhex("00 ff\nAb\t0c"), bytes.fromhex(""), bytes.fromhex("  "), bytes.maketrans(b"", b"") == bytes(range(256)))
    "#});
}

#[test]
fn encodes_and_decodes() {
    differential::compare(indoc! {r#"
        text = "añ€𝄞z"
        print(text.encode(), text.encode("UTF-8"), text.encode("utf8", "strict"), text.encode("ascii", "ignore"), text.encode("ascii", "replace"), text.encode("ascii", errors="backslashreplace"), text.encode("latin-1", "xmlcharrefreplace"), text.encode(errors="strict", encoding="U8"))
        for raw in [b"abc", b"\xc3\xb1", b"\xff", b"a\xc3", b"\xe2\x82", b"\xe2\x28\xa1", b"\xf0\x9d\x84", b"\xf0\x9d\x84z", b"\xed\xa0\x80", b"\xc0\x80", b"\xf5\x80", b"\xf4\x90\x80\x80", b"\xe0\x80\x80", b"ok\x80\x81ok"]:
            print(raw.decode("utf-8", "replace"), raw.decode(errors="ignore"), raw.decode("ascii", "backslashreplace"), raw.decode("latin1"), raw.decode("ISO-8859-1").encode("latin-1") == raw, raw.decode(errors="backslashreplace"))
            try:
                print(raw.decode())
            except UnicodeDecodeError as error:
                print("decode", error)
            try:
                print(raw.decode("ascii"))
            except ValueError as error:
                print(error)
            try:
                print(raw.decode("utf-8", "xmlcharrefreplace"))
            except TypeError as error:
                print("type")
        for word in ["é", "aéß", "a€b", "𝄞", "aéb€€"]:
            try:
                print(word.encode("ascii"))
            except UnicodeEncodeError as error:
                print(error)
            try:
                print(word.encode("latin-1"))
            except UnicodeError as error:
                print(error)
    "#});
}

#[test]
fn evaluates_named_arguments_in_order() {
    differential::compare(indoc! {r#"
        def note(n: int, b: bytes) -> bytes:
            print("note", n)
            return b
        def num(n: int) -> int:
            print("num", n)
            return n
        print(note(1, b"a b c").split(maxsplit=num(1), sep=note(2, b" ")), note(1, b"a,b,c").split(sep=note(2, b","), maxsplit=num(1)))
        print(note(1, b"abc").hex(bytes_per_sep=num(1), sep=":"))
    "#});
}

#[test]
fn method_values_and_iterables() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable, Iterable
        data = b"a,b"
        def grow() -> bytes:
            global data
            data += b",c"
            return b","
        print(data.split(grow()), data)
        def local(x: bytes) -> None:
            print(x.split((x := b",")), x)
            print(x.hex(bytes_per_sep=len(x := b"abcd"), sep=(":" if x else "-")), x)
            print(x.replace(b"a", x, len(x)))
        local(b"q,r")
        def apply(f: Callable[[bytes], bytes], x: bytes) -> bytes:
            return f(x)
        def text(f: Callable[[bytes], str], x: bytes) -> str:
            return f(x)
        print(apply(bytes.upper, b"abc"), text(bytes.decode, b"abc"), text(bytes.hex, b"abc"))
        def two(f: Callable[[bytes, bytes], list[bytes]], x: bytes) -> list[bytes]:
            return f(x, b",")
        print(two(bytes.split, b"a,b"))
        def mk(f: Callable[[int], bytes]) -> bytes:
            return f(3)
        print(mk(bytes))
        def gen() -> Iterable[bytes]:
            yield b"a"
            yield b"b"
        print(b"-".join(gen()), b"".join(sorted([b"b", b"a"])), b"".join([]))
        def it(xs: Iterable[int]) -> bytes:
            return bytes(xs)
        print(it(range(3)), it([1, 2]), it({3: 4}), bytes(x for x in range(2) if x))
        def kinds(xs: list[bytes | None]) -> None:
            for x in xs:
                if x is not None:
                    print(x.strip().decode().split(), x.count(b" "))
                print(b" a ".strip(x), b"a b".split(x, True))
        kinds([b" x y ", None, b"a"])
        def failing() -> Iterable[int]:
            yield 1
            yield 256
            print("not reached")
        try:
            bytes(failing())
        except ValueError as e:
            print("bad")
        match "é".encode():
            case b"\xc3\xa9": print("matched")
            case _: print("no")
        words = {w.decode(): len(w) for w in b"one two".split()}
        print(words, f"{b'abc'.title()!r} {b'x'.isalpha()}")
        print("a b".encode().split()[-1].decode("ascii").split("b"))
        a, _, c = b"k=v".partition(b"=")
        print(a, c, a.startswith(b"k") and c.isalpha())
        print(b"x" if b"abc".find(b"c") > 1 else b"y")
    "#});
}

#[test]
fn method_errors() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def attempt(call: Callable[[], bytes | int | str | list[bytes] | tuple[bytes, ...]]) -> None:
            try:
                print(call())
            except UnicodeDecodeError:
                print("UnicodeDecodeError")
            except UnicodeEncodeError:
                print("UnicodeEncodeError")
            except ValueError:
                print("ValueError")
            except TypeError:
                print("TypeError")
            except OverflowError:
                print("OverflowError")
            except MemoryError:
                print("MemoryError")


        data = b"abc"
        attempt(lambda: data.find(256))
        attempt(lambda: data.count(-1))
        attempt(lambda: data.index(b'z'))
        attempt(lambda: data.rindex(10**30))
        attempt(lambda: data.split(b''))
        attempt(lambda: data.rsplit(b''))
        attempt(lambda: data.partition(b''))
        attempt(lambda: data.rpartition(b''))
        attempt(lambda: data.split(None, 10**30))
        attempt(lambda: data.replace(b'a', b'b', 10**30))
        attempt(lambda: data.center(10**30))
        attempt(lambda: data.center(10**18))
        attempt(lambda: data.center(9, b'ab'))
        attempt(lambda: data.ljust(1, b''))
        attempt(lambda: data.zfill(10**30))
        attempt(lambda: data.expandtabs(2**31))
        attempt(lambda: data.hex(''))
        attempt(lambda: data.hex('é'))
        attempt(lambda: data.hex(b'\xff'))
        attempt(lambda: data.hex(':', 10**30))
        attempt(lambda: data.translate(b'abc'))
        attempt(lambda: bytes.maketrans(data, b''))
        attempt(lambda: bytes.fromhex('a'))
        attempt(lambda: bytes.fromhex('a b'))
        attempt(lambda: bytes.fromhex('é0'))
        attempt(lambda: bytes(-1))
        attempt(lambda: bytes(10**30))
        attempt(lambda: bytes(10**18))
        attempt(lambda: bytes([1, 256]))
        attempt(lambda: bytes([10**30]))
        attempt(lambda: bytes('é', 'ascii'))
        attempt(lambda: (data + b'\xff').decode())
        attempt(lambda: (data + b'\xff').decode('ascii', 'xmlcharrefreplace'))
    "#});
}

#[test]
fn hexadecimal_bytes() {
    differential::compare_since("3.14", "print(bytes.fromhex(b'00 ff'))\n");
}

#[test]
fn unions() {
    differential::compare(indoc! {"
        def convert(value: int | bytes | list[int]) -> bytes:
            return bytes(value)

        def find(part: int | bytes) -> int:
            return b'abc'.find(part)

        print(convert(2), convert(b'ab'), convert([1, 2]), convert(True))
        print(find(98), find(b'c'))
    "});
}

#[test]
fn objects_hold_bytes() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class Buf:
            empty = b""
            sep: bytes = b","

            def __init__(self, data: bytes, tail: bytes | None = None) -> None:
                self.data = data
                self.tail = tail
                self.parts: list[bytes] = []
                self.by: dict[bytes, int] = {}

            def add(self, more: bytes) -> bytes:
                self.data += more
                self.parts.append(more)
                self.by[more] = len(self.data)
                return self.data

            def text(self) -> str:
                return self.data.decode("utf-8")

            def split(self) -> list[bytes]:
                return self.data.split(self.sep)

            def decode(self) -> str:
                return "own " + self.data.decode()

            def join(self, xs: list[bytes]) -> bytes:
                return self.sep.join(xs)

            def reader(self) -> Callable[[int], int]:
                return lambda i: self.data[i]

            @property
            def upper(self) -> bytes:
                return self.data.upper()


        class Loud(Buf):
            sep = b";"

            def text(self) -> str:
                return super().text() + str(self.data)


        b = Buf(b"a,b")
        print(b.add(b",c"), b.data, b.text(), b.split(), b.decode(), b.join([b"x", b"y"]), b.upper)
        print(b.data[0], b.data[1:], b.data.find(b"b"), b.data.hex(), b.data == b"a,b,c", b.by, b.parts)
        print(b.tail is None, Buf.empty, Buf.sep.hex(), b.reader()(0), b"a" in b.data, len(b.data))
        l = Loud("a;é".encode(), b"t")
        print(l.text(), l.split(), l.join(b.parts), l.tail)
        t = l.tail
        if t is not None:
            print(t.title())
        bs: list[Buf] = [b, l]
        for x in bs:
            print(x.text(), x.data.count(b"a"))
            for n in x.data:
                print(n, end=" ")
        print()
        l.data = bytes([1, 2])
        del l.data
        try:
            print(l.data)
        except AttributeError as e:
            print(e)
        try:
            b.data = b"\xff"
            print(b.text())
        except UnicodeDecodeError as e:
            print("bad")
    "#});
}

#[test]
fn stored_functions_take_and_return_bytes() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def head(b: bytes) -> bytes:
            return b[:1]


        fs: dict[str, Callable[[bytes], bytes]] = {"h": head, "u": lambda b: b.upper(), "j": lambda b: b"-".join([b, b])}
        for k in fs:
            print(k, fs[k](b"xyz"))
        dec: Callable[[bytes], str] = lambda b: b.decode()
        enc: list[Callable[[str], bytes]] = [lambda s: s.encode(), lambda s: bytes(s, "ascii")]
        print(dec(b"q"), [e("w") for e in enc])
        make: Callable[[list[int]], bytes] = lambda xs: bytes(xs)
        print(make([1, 65]))


        def apply(f: Callable[[bytes], int], b: bytes) -> int:
            return f(b)


        print(apply(len, b"abc"), apply(lambda b: b.find(b"c"), b"abc"))
        try:
            make([300])
        except ValueError as e:
            print("range")
        u: bytes | Callable[[], bytes] = b"k"
        print(isinstance(u, bytes))
    "#});
}

#[test]
fn bytes_iterates_over_an_object_whose_index_method_raises_a_type_error() {
    differential::compare(include_str!("../fixtures/bytes_of_objects.py"));
}

#[test]
fn every_method_of_short_bytes() {
    differential::compare(Program::fixture("exhaustive", "bytes_methods.py"));
}
