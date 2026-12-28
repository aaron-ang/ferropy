from typing import Generic, Iterator, TypeVar

T = TypeVar("T")


class Ints:
    def __iter__(self) -> Iterator[int]:
        yield 1
        yield 2


class Floats:
    def __iter__(self) -> Iterator[float]:
        yield 1
        yield 2.5


class Mixed:
    def __iter__(self) -> Iterator[int | str]:
        yield 1
        yield "a"


class More(Ints):
    def __iter__(self) -> Iterator[bool]:
        yield True
        yield False


class Held(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def __iter__(self) -> Iterator[T]:
        yield self.item
        yield self.item


class Three:
    def __iter__(self) -> Iterator[int]:
        yield from [1, 2, 3]


def ints(a: int, b: int = 7) -> None:
    print("ints", a, b, a + b)


def floats(a: float, b: float) -> None:
    print("floats", a, b, a * 2, b / 2)


def mixed(a: int | str, b: int | str) -> None:
    print("mixed", a, b)


def both(xs: Ints) -> None:
    ints(*xs)


ints(*Ints())
floats(*Floats())
floats(*Ints())
mixed(*Mixed())
both(More())
ints(*Held(4))
mixed(*Held("x"))
floats(*Held(1.5))
try:
    ints(*Three())
except TypeError:
    print("TypeError")
