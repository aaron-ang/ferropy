from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from typing import Generic, Literal, Optional, TypeVar

T = TypeVar("T")


@dataclass
class Box(Generic[T]):
    v: T
    more: list[T] = field(default_factory=list)

    def get(self) -> T:
        return self.v


print(Box(1), Box("a").get() + "b", Box[float](1), Box(1) == Box(1), Box([1], [[2]]))


@dataclass
class Fn:
    f: Callable[[int], int]
    n: int = 1

    def run(self) -> int:
        return self.f(self.n)


def double(x: int) -> int:
    return x * 2


print(Fn(double).run(), Fn(lambda q: q + 7, 3).run())


def gen() -> Iterator[int]:
    yield 1
    yield 2


@dataclass
class G:
    it: Iterator[int] = field(default_factory=gen)


g = G()
print(next(g.it), list(g.it))


@dataclass
class Colls:
    s: list[int] | tuple[int, ...] = (1, 2)
    m: dict[str, int] = field(default_factory=dict)
    lit: Literal["a", "b"] = "a"
    opt: Optional[list[int]] = None
    fs: frozenset[int] = frozenset({1})
    pair: tuple[int, str] = (1, "x")
    obj: object = None


c = Colls()
print(c, c == Colls(), c == Colls(obj=3), Colls([1, 2]) == Colls())
print(Colls(obj=Box(3)))


class P:
    def __init__(self, a: int) -> None:
        self.a = a
    def __repr__(self) -> str:
        return f'P{self.a}'


@dataclass
class H:
    """The decorator makes no docstring, which would format the default."""

    p: P = P(3)
    q: "H | None" = None


print(H(), H(q=H()), H() == H(P(3)))


class Weird:
    def __init__(self, n: int) -> None:
        self.n = n

    def __eq__(self, other: object) -> bool:
        print("eq", self.n)
        return isinstance(other, Weird) and self.n == other.n

    def __repr__(self) -> str:
        print("repr", self.n)
        return f"W{self.n}"


@dataclass
class HW:
    a: Weird
    b: Weird
    c: int = 0


w = Weird(1)
print(HW(w, Weird(2)) == HW(w, Weird(2)))
print(HW(w, Weird(2)) == HW(w, Weird(3), 4))
h = HW(w, w)
print(h == h, h != h)
print(h)


@dataclass
class Loop:
    me: object = None
    n: int = 0


l1 = Loop()
l1.me = l1
print(l1)
l2 = Loop([l1])
l1.me = [l2]
print(l1, l2)


@dataclass
class D:
    x: int
    log: list[str] = field(default_factory=list)

    def __del__(self) -> None:
        print("del", self.x)


def use() -> None:
    d = D(1)
    d = D(2)
    print(d)


use()


@dataclass
class V:
    x: int
    y: int

    def __post_init__(self) -> None:
        if self.x < 0:
            raise ValueError(f"bad {self.x}")
        self.y += 1

    def __add__(self, o: "V") -> "V":
        return V(self.x + o.x, self.y + o.y)

    def __lt__(self, o: "V") -> bool:
        return self.x < o.x


print(V(1, 2) + V(3, 4), min(V(2, 1), V(1, 1)))
try:
    V(-1, 0)
except ValueError as e:
    print(e)
print(list(map(Box, [1, 2])))


@dataclass
class Counter:
    n: int = 0
    N = 3

    def bump(self) -> int:
        self.n += 1
        return self.n


q = Counter()
q.bump()
print(q, Counter.n)
