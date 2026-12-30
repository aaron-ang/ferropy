# ty keeps `Self` next to a subclass in the type of a variable that a method
# sets to either, although an object of the subclass is one of the class.
from __future__ import annotations

from typing import Self


class A:
    kind = "a"

    def __init__(self, n: int) -> None:
        self.n = n

    @property
    def twice(self) -> int:
        return self.n * 2

    def name(self) -> str:
        return "A"

    def __eq__(self, other: object) -> bool:
        return isinstance(other, A) and other.n == self.n

    def __hash__(self) -> int:
        return self.n

    def __lt__(self, other: A) -> bool:
        return self.n < other.n

    def __add__(self, k: int) -> int:
        return self.n + k

    def __call__(self, k: int) -> int:
        return self.n * k

    def __getitem__(self, k: int) -> int:
        return self.n - k

    def __len__(self) -> int:
        return self.n

    def pick(self, again: bool) -> None:
        a = self
        if again:
            a = B(9)
        print(a.n, a.twice, a.name(), a.kind, type(a).__name__)
        print(a == self, a < self, a + 1, a(2), a[1], len(a), bool(a), hash(a))
        a.n += 1
        a.n = a.n * 2
        print(a.n, self.n)
        print(isinstance(a, B), a is self)
        del a.n
        try:
            print(a.n)
        except AttributeError:
            print("gone")
        a.n = 4

    def chained(self) -> str:
        return (self if self.n else B(1)).name() + (B(2) if self.n else self).name()

    def matched(self, again: bool) -> str:
        a = B(3) if again else self
        match a:
            case B():
                return f"B{a.n}"
            case A():
                return f"A{a.n}"


class B(A):
    kind = "b"

    def __init__(self, n: int) -> None:
        super().__init__(n + 100)

    def name(self) -> str:
        return "B"


# Inherits the methods that join `self` with a `B`, which is not a `C`.
class C(A):
    kind = "c"

    def name(self) -> str:
        return "C"


class D(C):
    pass


for item in [A(1), B(2), C(3), D(4)]:
    item.pick(True)
    item.pick(False)
    print(item.chained(), item.matched(True), item.matched(False))


class Base:
    def __init__(self, n: int) -> None:
        self.n = n

    def name(self) -> str:
        return "Base"


class Left(Base):
    def name(self) -> str:
        return "Left"


class Right(Base):
    def go(self, again: bool) -> str:
        a = self
        if again:
            a = Left(5)
        return a.name() + str(a.n)

    def name(self) -> str:
        return "Right"


class Last(Right):
    def name(self) -> str:
        return "Last"


print(Right(1).go(True), Right(1).go(False), Last(2).go(False))


class Maker:
    def __init__(self, n: int) -> None:
        self.n = n

    def pick(self, other: "Made", again: bool) -> Self | Made:
        return other if again else self

    @classmethod
    def make(cls, again: bool) -> Self | Made:
        return Made(1) if again else cls(2)

    def use(self) -> int:
        return self.pick(Made(5), True).n + self.pick(Made(5), False).n

    @classmethod
    def cmake(cls, n: int, again: bool) -> tuple[int, str]:
        if again:
            cls = Made
        return cls(n).n, cls.__name__


class Made(Maker):
    def only(self) -> int:
        return self.n * 7

    def both(self, a: Maker) -> int:
        x = self
        if a.n:
            x = a
        return x.n


print(
    Maker(1).use(),
    Made(2).use(),
    Maker(1).pick(Made(3), True).n,
    Maker.make(True).n,
    Made.make(False).n,
)


print(
    Maker.cmake(1, True),
    Maker.cmake(1, False),
    Made.cmake(1, False),
    Made(1).both(Maker(3)),
    Made(1).both(Maker(0)),
)
