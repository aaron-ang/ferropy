import dataclasses
from collections.abc import Callable
from dataclasses import KW_ONLY, dataclass, field
from typing import ClassVar, Generic, TypeVar


@dataclass
class P:
    x: int
    y: int = 0


@dataclass(kw_only=True)
class K:
    a: str
    b: float = 1.5


counts: list[int] = []


def make() -> list[int]:
    counts.append(0)

    return [len(counts)]


LIMIT = 5


@dataclasses.dataclass()
class Q:
    p: P
    tags: list[str] = field(default_factory=list)
    n: int | None = field(default=None)
    limit: int = LIMIT + 1
    made: list[int] = field(default_factory=make)
    _: KW_ONLY
    table: dict[str, int] = field(default_factory=dict)
    z: P = field(default_factory=lambda: P(9))
    flag: bool = False
    total: ClassVar[int] = 7

    def __post_init__(self) -> None:
        self.limit += 1
        Q.total += 1

    def size(self) -> int:
        return len(self.tags) + self.limit


@dataclass
class Node:
    value: int
    next: "Node | None" = None


@dataclass
class Empty:
    pass


@dataclass
class Fn:
    f: Callable[[int], int]
    self: int = 3


T = TypeVar("T")


@dataclass
class Box(Generic[T]):
    item: T


@dataclass
class H:
    x: int

    def __hash__(self) -> int:
        return self.x


p = P(1)
print(p, P(y=3, x=2), p == P(1, 0), p != P(1), p == P(2), p == 3)
print(K(a="q"), K(b=2.0, a="'"))
q = Q(P(1), ["a"], flag=True)
r = Q(p)
print(q, r, q == r, q.size(), Q.total, counts)
r.tags.append("b")
print(r.tags, Q(p).tags)
n = Node(1)
n.next = n
print(n, n == n, [n])
print(Empty(), Empty() == Empty())
print(Fn(lambda v: v + 1, self=4).f(2), Fn(abs, self=4).self)
print(Box(3), Box("s") == Box("s"), Box([1]).item)
print({H(1): 2}[H(1)], repr(P(5)), str(P(6)), f"{P(7)}")
match P(3, 4):
    case P(a, b):
        print(a, b)
try:
    hash(P(1))
except TypeError:
    print("unhashable")
P.y = 9
print(P(1), P.y)
args = (4, 5)
print(P(*args), P(**{"x": 1}))
print([P(i) for i in range(3)], P(True) == P(1))
c: Callable[[int], P] = P
print(c(4), list(map(P, [1, 2])))
print(q.p is p, P.__repr__(p), p.__repr__())
