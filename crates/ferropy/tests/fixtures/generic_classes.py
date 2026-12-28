from collections.abc import Callable
from typing import Generic, TypeVar

K = TypeVar("K")
V = TypeVar("V")
U = TypeVar("U")
N = TypeVar("N", int, float)
B = TypeVar("B", bound="Animal")


class Animal:
    def noise(self) -> str:
        return "..."


class Dog(Animal):
    def noise(self) -> str:
        return "woof"


class Pair(Generic[K, V]):
    def __init__(self, k: K, v: V) -> None:
        self.k = k
        self.v = v

    def flip(self) -> "Pair[V, K]":
        return Pair(self.v, self.k)

    def map(self, f: Callable[[V], U]) -> "Pair[K, U]":
        return Pair(self.k, f(self.v))

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Pair) and self.k == 3

    def __repr__(self) -> str:
        return f"Pair({self.k!r}, {self.v!r})"


class Named(Pair[str, V]):
    def name(self) -> str:
        return self.k + '!'


class IntPair(Pair[int, int]):
    def total(self) -> int:
        return self.k + self.v


class Num(Generic[N]):
    def __init__(self, n: N) -> None:
        self.n = n

    def double(self) -> N:
        return self.n + self.n




p = Pair("a", 2)
print(p.flip().k + 1, p.map(lambda v: v * 1.5).v)
print(p, p == Pair("a", 3), p != Pair("b", 3))
print(Named("n", [1]).name(), IntPair(1, 2).total(), IntPair(1, 2).flip().k)
print(Num(2).double(), Num(1.5).double())
