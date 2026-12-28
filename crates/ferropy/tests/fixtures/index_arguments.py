class Position:
    def __init__(self, n: int) -> None:
        print("new", n)
        self.n = n

    def __index__(self) -> int:
        print("index", self.n)
        return self.n


class Child(Position):
    pass


class Real:
    def __init__(self, n: float) -> None:
        print("new", n)
        self.n = n

    def __float__(self) -> float:
        print("float", self.n)
        return self.n


class Yes:
    def __index__(self) -> int:
        return True


class Fails:
    def __index__(self) -> int:
        raise KeyError("index")


class Shrinks:
    def __init__(self) -> None:
        self.xs: list[Shrinks] = []

    def __index__(self) -> int:
        self.xs.pop()
        return 1


def number(n: int) -> int:
    print("number", n)
    return n


def data() -> bytes:
    print("data")
    return b"abcabc"


def digits() -> str:
    print("digits")
    return "11"


def search(i: Position) -> None:
    print(data().find(Position(97), i, Position(5)), data().count(b"a", number(0), i))
    print(i in data(), i not in data(), data().replace(b"a", b"b", i))
    print(data().split(maxsplit=i, sep=b"b"), data().center(i, b"x"), bytes(i))


def convert(i: Position) -> None:
    print(int(digits(), i), round(12.345, i))
    print(complex(i), complex(i, Real(2.0)), complex(Real(1.5), number(3)))


def positions() -> None:
    xs = [1, 2, 3]
    print(xs.index(2, Position(0), number(3)), xs.index(2, Position(1), Position(3)))
    print((1, 2).index(2, Position(0)), xs.pop(Position(0)), xs)


def items(xs: list[Position]) -> None:
    print(bytes(xs), bytes((Position(4), 5)), bytes(x for x in xs))
    print(bytes([Yes(), Yes()]), Yes() in b"\x01", bytes(Yes()))
    shrinks = Shrinks()
    shrinks.xs = [shrinks, shrinks, shrinks]
    print(bytes(shrinks.xs), len(shrinks.xs))


def failures() -> None:
    try:
        print(bytes([Fails()]))
    except KeyError:
        print("item")
    try:
        print(data().find(b"a", Fails()))
    except KeyError:
        print("bound")
    try:
        print(data().find(Fails()))
    except KeyError:
        print("needle")
    try:
        print(int("zz", Fails()))
    except KeyError:
        print("base")
    # CPython replaces the exception of the method here.
    try:
        print(Fails() in data())
    except TypeError:
        print("member")
    try:
        print(Position(300) in data())
    except ValueError:
        print("range")


def main() -> None:
    search(Position(2))
    search(Child(3))
    convert(Position(2))
    convert(Child(3))
    positions()
    items([Position(1), Child(2)])
    failures()


main()
