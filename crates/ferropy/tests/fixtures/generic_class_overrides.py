from typing import Generic, Optional, TypeVar

T = TypeVar("T")


class Handler(Generic[T]):
    def __init__(self) -> None:
        self.last = ""

    def handle(self, x: T) -> str:
        return str(x)

    def many(self, x: T, *rest: T, sep: Optional[T] = None) -> str:
        return f"{x} {rest} {sep}"

    def rest(self, *xs: T) -> str:
        return str(xs)

    @property
    def p(self) -> str:
        return self.last

    @p.setter
    def p(self, x: T) -> None:
        self.last = str(x)


class Ints(Handler[int]):
    def handle(self, x: int) -> str:
        return str(x + 1)

    @property
    def p(self) -> str:
        return self.last

    @p.setter
    def p(self, x: int) -> None:
        self.last = str(x * 2)


class Strs(Handler[str]):
    def handle(self, x: str) -> str:
        return x + "!"

    def many(self, x: str, *rest: str, sep: Optional[str] = None) -> str:
        return x + str(len(rest)) + ("-" if sep is None else sep)

    @property
    def p(self) -> str:
        return self.last

    @p.setter
    def p(self, x: str) -> None:
        self.last = x + "?"

    def rest(self, *xs: str) -> str:
        return "/" + str(xs)


class Flags(Handler[bool]):
    def handle(self, x: bool) -> str:
        return "on" if x else "off"


class Lists(Handler[list[int]]):
    def handle(self, x: list[int]) -> str:
        x.append(len(x))
        return str(x)


class Floats(Handler[float]):
    def handle(self, x: float) -> str:
        return str(x / 2)


def ints(h: Handler[int], n: int) -> None:
    print(h.handle(n), h.handle(4), h.many(n, 5, 6, sep=n))
    print(Handler.handle(h, n), h.rest(n, 2))
    h.p = n
    print(h.p)
    h.p = 8
    print(h.p)


def strs(h: Handler[str], s: str) -> None:
    print(h.handle(s), h.handle("lit"), s, h.many(s, s, sep=s), h.many(s), s)
    h.p = s
    print(h.p, s, h.rest(), h.rest(s), h.rest(s, s))


def flags(h: Handler[bool], f: bool) -> None:
    print(h.handle(f), h.handle(True), h.handle(not f))


def lists(h: Handler[list[int]], v: list[int]) -> None:
    print(h.handle(v), v, h.handle([7]))


def floats(h: Handler[float], v: float) -> None:
    print(h.handle(v), h.handle(1), h.handle(2.5))


ints(Ints(), 3)
ints(Handler(), 3)
strs(Strs(), "a")
strs(Handler(), "b")
flags(Flags(), True)
flags(Handler(), False)
lists(Lists(), [1, 2])
lists(Handler(), [1])
floats(Floats(), 3)
floats(Handler(), 1.5)
