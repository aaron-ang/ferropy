from collections.abc import Callable


def apply(g: Callable[[int], int], x: int) -> int:
    return g(x)


def show(s: str) -> None:
    try:
        print(repr(int(s)))
    except ValueError:
        print("ValueError")


def with_base(s: str, base: int) -> None:
    try:
        print(repr(int(s, base)) if len(s) < 20 else int(s, base) % 997)
    except ValueError:
        print("ValueError")


def from_float(x: float) -> None:
    try:
        print(int(x))
    except ValueError:
        print("ValueError")
    except OverflowError:
        print("OverflowError")


def from_bytes(data: bytes) -> None:
    try:
        print(int(data))
    except ValueError:
        print("ValueError")


def digits(s: str) -> None:
    try:
        print(int(s) % 997)
    except ValueError:
        print("ValueError")


class Holder:
    def __init__(self, text: str) -> None:
        self.text = text


def shapes(d: dict[str, str], xs: list[str], h: Holder) -> None:
    print(int(d["k"]), int(xs[0]), int(h.text))
    print([10, 20, 30][int(xs[1])], {7: "a"}[int(d["k"])])
    for i in range(int(h.text)):
        print("i", i)


def narrowed(v: int | str) -> None:
    if isinstance(v, str):
        print(int(v))
    else:
        print(int(v))


def failures(words: list[str]) -> None:
    for word in words:
        n = -1
        try:
            n = int(word)
            print("ok", n)
        except ValueError:
            print("failed, n is", n)


def flags(b: bool, n: int) -> None:
    print(int(b), int(n), int())


def main() -> None:
    for text in [
        "5", " 42 ", "+7", "-0", "1_0", "1__0", "_1", "1_", "1_.0", "+-5", "- 5",
        "\u0661\u0665", "\uff11", "\u200b1", "\x1c1", "0x10", "010", "00", "0_0",
        "\x00", "", "1e5", "1_0_0", "\u00a012\u00a0", "\u2003 7",
    ]:
        show(text)
    for text, base in [
        ("0x1f", 16), ("0b1", 16), ("0b1", 0), ("0o17", 0), ("0x_1f", 16),
        ("010", 0), ("00", 0), ("0_0", 0), ("ff", 16), ("zz", 36), ("1", 1),
        ("1", 37), ("1", 0), ("0x", 16), ("0_x1", 16), ("1", 2), ("12", 2),
        ("-ff", 16), ("+z", 36), ("0X1F", 0), ("0o_7", 8),
    ]:
        with_base(text, base)
    for x in [2.7, -2.7, -0.5, 1e30, 2.0 * 1e308 * 10, -0.0, float("nan")]:
        from_float(x)
    for data in [b"12", b" 1 ", b"\t7\n", b"1_0", b"\x1c1", b"\xd9\xa1", b"", b"0x10"]:
        from_bytes(data)
    flags(True, 7)
    print(apply(int, 7), apply(int, -3))
    digits("1" * 4300)
    digits("1" * 4301)
    digits("0" * 4300 + "1")
    print(int("f" * 4301, 16) % 997, int("1" * 4301, 2) % 997)
    with_base("1" * 4301, 3)
    with_base("1" * 4300, 3)
    shapes({"k": "7"}, ["3", "2"], Holder("4"))
    narrowed("9")
    narrowed(4)
    failures(["1", "x", "3"])


main()
