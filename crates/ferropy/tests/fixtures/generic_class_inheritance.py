from collections.abc import Callable
from typing import Generic, TypeVar

T = TypeVar("T")
U = TypeVar("U")
N = TypeVar("N", bound=float)


class Base(Generic[T]):
    count: int = 0
    log: list[str] = []

    def __init__(self, item: T) -> None:
        self.item: T = item
        Base.count += 1

    def get(self) -> T:
        return self.item

    def also(self, other: T, flag: bool) -> T:
        return other if flag else self.get()

    def each(self, f: Callable[[T], None]) -> None:
        f(self.item)

    def many(self, n: int) -> list[T]:
        return [self.item] * n

    def pair(self, u: U) -> tuple[T, U]:
        return (self.item, u)

    @property
    def prop(self) -> T:
        return self.item

    @prop.setter
    def prop(self, v: T) -> None:
        self.item = v

    @staticmethod
    def ident(x: U) -> U:
        return x


class Ints(Base[int]):
    def get(self) -> int:
        return super().get() + 100

    def twice(self) -> int:
        return self.item * 2


class Both(Base[T]):
    def __init__(self, item: T, second: T) -> None:
        super().__init__(item)
        self.second = second

    def get(self) -> T:
        return self.second


class Outer(Generic[N]):
    def __init__(self, inner: Base[N]) -> None:
        self.inner = inner

    def total(self) -> float:
        return self.inner.get() + 1

    def value(self) -> N:
        return self.inner.get()


def use(b: Base[int]) -> int:
    return b.get() + b.prop


def first(b: Base[T]) -> T:
    return b.item


print(use(Base(1)), use(Ints(2)), use(Both(3, 4)), Base.count)
i = Ints(5)
i.prop = i.prop + 1
i.prop += 1
print(i.twice(), i.get(), i.also(3, True), i.also(3, False))
i.each(lambda v: print("each", v + 1))
print(i.many(2), i.pair("x"), i.pair(1.5)[1])
print(first(i) + 1, first(Base("s")) + "t", first(Base[list[int]]([1]))[0] + 1)
print(Outer(Base(2)).total(), Outer(Base(2.5)).value(), Outer(Base(2)).value() + 1)
print(Base.ident(3) + 1, Base[int].ident("q") + "r")
f = Base[float](1)
print(f.get(), f.item / 2)
o: Base[int | None] = Base(None)
print(o.get() is None, o.item)
o.item = 3
item = o.get()
if item is not None:
    print(item + 1)
n = Base(Base(7))
print(n.item.item + 1, n.get().get() + 1)
