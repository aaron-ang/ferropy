from collections.abc import Iterable, Iterator
from typing import TypeVar

T = TypeVar("T")


class Base:
    def __init__(self, n: int) -> None:
        self.n = n

    def each(self) -> Iterator[int]:
        yield self.n

    def wrap(self, value: T) -> T:
        return value

    def fold(self, items: list[T], start: T) -> T:
        return items[0] if items else start

    def both(self) -> Iterator[int]:
        yield from self.each()
        yield -1

    def copy(self) -> "Base":
        return self.wrap(self)

    @classmethod
    def make(cls, count: int) -> Iterator["Base"]:
        for i in range(count):
            yield cls(i)

    def __del__(self) -> None:
        print("del", self.n)


class Child(Base):
    def each(self) -> Iterator[int]:
        for value in super().each():
            yield value * 10
        try:
            yield 7
        finally:
            print("child closed")

    def fold(self, items: list[T], start: T) -> T:
        print("fold")
        return super().fold(items, start)

    def wrap(self, value: T) -> T:
        print("wrap")
        return super().wrap(value)


class Other(Base):
    def both(self) -> Iterator[int]:
        return super().both()


def take(b: Base) -> None:
    for value in b.each():
        print(value)
    for value in b.both():
        print("both", value)
        break
    print(b.wrap(1), b.wrap("s"), b.wrap(b) is b, b.copy() is b)
    print(b.fold([1], 2) == 1, b.fold([b], b).n)


def first(items: Iterable[Base]) -> int:
    for item in items:
        return item.n
    return -1


def pick(a: T, b: T, left: bool) -> T:
    return a if left else b


def main() -> None:
    child = Child(2)
    take(child)
    take(Base(1))
    take(Other(3))
    for made in Child.make(2):
        take(made)
    print(first(Child.make(3)))
    base: Base = child
    print(pick(child, child, False) is child)
    print(Base.fold(child, [child], child) is child)


main()
