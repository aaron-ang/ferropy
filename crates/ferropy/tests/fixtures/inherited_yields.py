from collections.abc import Iterator
from typing import TypeVar

T = TypeVar("T")


class Root:
    def each(self) -> Iterator[str]:
        yield "root"

    def keep(self, value: T) -> T:
        return value


class Left(Root):
    def each(self) -> Iterator[str]:
        yield "left"
        yield from super().each()

    def keep(self, value: T) -> T:
        print("left keeps")
        return super().keep(value)


class Right(Root):
    def each(self) -> Iterator[str]:
        try:
            yield "right"
            yield from super().each()
        finally:
            print("right closed")

    def keep(self, value: T) -> T:
        print("right keeps")
        return super().keep(value)


class Both(Left, Right):
    def __init__(self) -> None:
        self.count = 0

    def total(self) -> int:
        for part in self.each():
            print(part)
            self.count += 1
            if self.count == 2:
                break
        return self.count


def show(root: Root) -> None:
    for part in root.each():
        print(part)
    print(root.keep(3), root.keep("x"), root.keep(root) is root)


both = Both()
print(both.total())
show(both)
show(Left())
