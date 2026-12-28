from collections.abc import Callable


def apply(g: Callable[[float], float], x: float) -> float:
    return g(x)


def show(s: str) -> None:
    try:
        print(repr(float(s)))
    except ValueError:
        print("ValueError")


def from_bytes(data: bytes) -> None:
    try:
        print(repr(float(data)))
    except ValueError:
        print("ValueError")


def from_number(v: int | float | bool) -> None:
    try:
        print(repr(float(v)))
    except OverflowError:
        print("OverflowError")


def narrowed(v: int | str) -> None:
    if isinstance(v, str):
        print(repr(float(v)))
    else:
        print(repr(float(v)))


class Holder:
    def __init__(self, text: str) -> None:
        self.text = text


def shapes(d: dict[str, str], xs: list[str], h: Holder) -> None:
    print(repr(float(d["k"])), repr(float(xs[0])), repr(float(h.text)))


def failures(words: list[str]) -> None:
    for word in words:
        x = -1.0
        try:
            x = float(word)
            print("ok", repr(x))
        except ValueError:
            print("failed, x is", repr(x))


def main() -> None:
    for text in [
        "nan", "-nan", "+nan", "NaN", "inf", "-inf", "+Infinity", "-INFINITY",
        "-0.0", "0", "1_0.5", "1_0.0_1", "1e1_0", "1_e5", "1e_5", "1__0",
        "1e400", "-1e400", "1e-400", ".5", "5.", "1.e5", "+.5", "1E+5",
        "  2.5\t", "\u0661.5", "\uff11.5", "\u200b1", "\x1c1", "", ".", "e5",
        "1 2", "0x10", "--1", "nan(1)", "\x00",
    ]:
        show(text)
    for data in [b"1.5", b" 2 ", b"1_0.5", b"\x1c1", b"\xd9\xa1", b"", b"inf"]:
        from_bytes(data)
    for value in [True, 7, 2**1024 - 2**970, 2**1024 - 2**970 - 1, 10**400, -3]:
        from_number(value)
    from_number(2.5)
    print(repr(float()), repr(float(False)), repr(float(True)))
    print(repr(apply(float, 7)), repr(apply(float, -3)))
    narrowed("9")
    narrowed(4)
    shapes({"k": "7"}, ["3"], Holder("4.5"))
    failures(["1", "x", "3e2"])


main()
