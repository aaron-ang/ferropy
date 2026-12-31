from __future__ import annotations

import dataclasses
import typing as t
from collections.abc import Callable
from dataclasses import dataclass, field
from typing import ClassVar, Final, final


@dataclass
class Nums:
    i: int
    f: float = 1
    o: int | None = None
    u: int | str = "s"
    c: complex = 1j
    big: int = 10**30
    b: bytes = b"x"


print(Nums(True), Nums(True).i + 1)
print(Nums(1, 2), Nums(1, 2.0) == Nums(1, 2))
print(Nums(1, float("nan")) == Nums(1, float("nan")))
n = float("nan")
print(Nums(1, n) == Nums(1, n))
print(Nums(1, -0.0) == Nums(1, 0.0), Nums(1, -0.0))
print(Nums(f=3, i=2, u=5, o=7))
x = Nums(1)
print(x == x, x != x, x == 1, x != 1, x is x)


@dataclass
class Bag:
    items: list[int] = field(default_factory=list)
    names: dict[str, int] = field(default_factory=dict)
    seen: set[int] = field(default_factory=set)
    t: tuple[int, ...] = ()


b = Bag()
b.items.append(1)
print(b, Bag())
args = ([4],)
print(Bag(*args))
kw = [1, 2]
print(Bag(kw, t=(1,)))


def noisy(tag: str) -> str:
    print("noisy", tag)
    return tag


def make() -> list[str]:
    print("make")
    return ["m"]


@dataclass
class F:
    a: str
    b: list[str] = field(default_factory=make)
    c: list[str] = field(default_factory=lambda: [noisy("c")])
    d: str = "d"


print(F(noisy("a")))
print(F(noisy("a"), c=[noisy("cc")]))
print(F(d=noisy("dd"), a=noisy("aa")))
new = F
print(new("q"))


def boom() -> int:
    raise ValueError("boom")


@dataclass
class B:
    x: int = field(default_factory=boom)


try:
    B()
except ValueError as e:
    print("caught", e)
print(B(3))


@dataclass
class Own:
    x: int = 5
    y: int = 6

    def __init__(self, z: int) -> None:
        self.x = z

    def __repr__(self) -> str:
        return f"Own<{self.x},{self.y}>"

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Own) and self.x == other.x


print(Own(3), Own(3) == Own(3), Own(3) == Own(4))


@dataclass(init=False)
class NoInit:
    x: int
    y: int = 4


z = NoInit()
try:
    print(z)
except AttributeError as e:
    print(type(e).__name__)
z.x = 3
print(z)


@dataclass(repr=False, eq=True)
class NoRepr:
    x: int


print(NoRepr(1) == NoRepr(1), repr(NoRepr(1)).startswith("<"))


@dataclass
class Hashed:
    x: int

    def __hash__(self) -> int:
        return hash(self.x)


print({Hashed(1): 2}[Hashed(1)], len({Hashed(1), Hashed(1), Hashed(2)}))
try:
    print(hash(Nums(1)))
except TypeError:
    print("unhashable")

d = Nums(1)
del d.i
try:
    print(d)
except AttributeError as e:
    print(type(e).__name__)
del Nums(1).o
d = Nums(1, o=3)
del d.o
print(d.o)


@dataclass
class Selfish:
    self: int
    other: int = 2


print(Selfish(self=1), Selfish(1) == Selfish(1, 2))


@dataclass
class Tree:
    kids: list[Tree] = field(default_factory=list)
    parent: Tree | None = None


r = Tree()
k = Tree(parent=r)
r.kids.append(k)
print(r, k)
print(r == r)


def pat(v: object) -> str:
    match v:
        case Nums(1, f=f):
            return f"one {f}"
        case Nums(o=None, f=f):
            return f"nums {f}"
        case Bag([x, *_]):
            return f"bag {x}"
        case Bag():
            return "bag"
        case _:
            return "no"


print(pat(Nums(1)), pat(Nums(2)), pat(Bag([3])), pat(Bag()), pat(3))


@final
@dataclasses.dataclass(kw_only=True)
class Kw:
    a: int
    b: int = field(kw_only=False)
    c: ClassVar[int] = 9
    d: t.ClassVar[int] = 10
    e: Final[int] = 3


print(Kw(1, a=2), Kw.c, Kw.d, Kw(1, a=2, e=8))


@dataclass
class Mix:
    a: int
    _: dataclasses.KW_ONLY
    b: int = 2
    c: list[int] = field(default_factory=lambda: [1])


print(Mix(1), Mix(1, b=3), Mix(c=[], a=0))
fn = Mix
print(fn(1, b=4))


@dataclass
class Doc:
    """doc"""

    plain = 3
    x: int = 4

    @property
    def twice(self) -> int:
        return self.x * 2

    @classmethod
    def of(cls, x: int) -> Doc:
        return cls(x)

    @staticmethod
    def zero() -> Doc:
        return Doc(0)


print(Doc(), Doc.of(3), Doc.zero().twice, Doc.plain)
Doc.x = 100
print(Doc(), Doc.x)
print([Doc(i) for i in range(3)], sorted([Doc(3), Doc(1)], key=lambda q: q.x))
print(Doc(1) in [Doc(1)], [Doc(1)].index(Doc(1)), [Doc(1)] == [Doc(1)], (Doc(1),) == (Doc(1),))
print(f"{Doc(1)} {Doc(1)!r:>12}|", str(Doc(2)))


@dataclass
class Post:
    a: int
    b: int = 0
    total: int = 0

    def __post_init__(self, extra: int = 5) -> None:
        self.total = self.a + self.b + extra


print(Post(1), Post(1, 2, 99))


@dataclass
class Empty:
    pass


print(Empty(), Empty() == Empty(), Empty() == Nums(1))


def choose(tag: str) -> Callable[[], list[str]]:
    print("choose", tag)
    return make


# The class statement evaluates a factory that nothing calls.
@dataclass(init=False)
class Unused:
    x: list[str] = field(default_factory=choose("unused"))


@dataclass
class Replaced:
    x: list[str] = field(default_factory=choose("replaced"))

    def __init__(self, x: list[str]) -> None:
        self.x = x


print(Replaced(["r"]))
