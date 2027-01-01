# Classes that use the options `order`, `frozen`, `unsafe_hash` and `slots`.
from __future__ import annotations

from dataclasses import dataclass, field


@dataclass(frozen=True, order=True, slots=True)
class P:
    x: int
    y: float = 1.5
    tags: tuple[str, ...] = ()

    def moved(self, by: int) -> P:
        return P(self.x + by, self.y, self.tags)


a, b = P(1), P(2, 0.5, ("a",))
print(a, b, a < b, a <= a, a > b, b >= a, hash(a) == hash(P(1)), {a, b, P(1)} == {b, a})
print(sorted([b, a, a.moved(5)]), max(a, b), [a] < [b], (a, 1) < (a, 2))
print({a: 1}[P(1)])


@dataclass(frozen=True)
class Q:
    x: int
    total: int = 0
    names: list[int] = field(default_factory=list)

    def __post_init__(self) -> None:
        object.__setattr__(self, "total", self.x * 2)


q = Q(4)
print(q, q == Q(4))
try:
    print(hash(q))
except TypeError as e:
    print("unhashable")


@dataclass(frozen=True)
class Own:
    x: int

    def __init__(self, x: int) -> None:
        object.__setattr__(self, "x", x + 1)


print(Own(1), Own(1) == Own(1), hash(Own(1)) == hash(Own(1)))


@dataclass(eq=False)
class Id:
    x: int


i = Id(1)
print(i == Id(1), i == i, len({i, Id(1)}), i)


@dataclass(order=True)
class Opt:
    v: int | None
    w: int = 0


print(Opt(None, 1) < Opt(None, 2))
try:
    print(Opt(None) < Opt(1))
except TypeError as e:
    print("TypeError")


@dataclass(order=True)
class Other:
    v: int = 0


def less(a: object, b: Opt) -> bool:
    return a == b


print(less(Other(), Opt(0)))
xs: list[Opt] = [Opt(3), Opt(1, 5), Opt(1, 2)]
xs.sort()
print(xs, min(xs))

class Key:
    def __init__(self, n: int) -> None:
        self.n = n
    def __lt__(self, other: Key) -> bool:
        print("lt")
        return self.n < other.n

@dataclass(order=True)
class Keyed:
    k: Key
    n: int = 0

@dataclass(order=True)
class T:
    v: int
    kids: list[T]

@dataclass(slots=True)
class S:
    a: int = 3
    c = 5
    def up(self) -> int:
        self.a += 1
        return self.a

print(Keyed(Key(1)) < Keyed(Key(2)), Keyed(Key(1)) > Keyed(Key(2)))
print(T(1, []) < T(1, [T(2, [])]), S().up(), S.c, S(4), S() == S(3))
for n in ("a", "zz"):
    s = S()
    print(getattr(s, n, None), hasattr(s, n))
    try:
        setattr(s, n, 9)
        print(s)
    except AttributeError as e:
        print("AttributeError")


@dataclass(frozen=True, slots=True, order=True)
class V:
    x: int = 1
    y: int | None = None
    z: float = 2


def shape(v: object) -> str:
    match v:
        case V(1, None):
            return "one"
        case V(x, y=int() as y):
            return f"{x} {y}"
        case V(z=z):
            return f"z{z}"
        case S(a):
            return f"s{a}"
        case _:
            return "none"


def add(v: V) -> float:
    y = v.y
    if y is not None:
        return v.x + y + v.z
    return v.x + v.z


for v in (V(), V(2, 3), V(5), V(z=1.5, x=4)):
    print(shape(v), add(v), getattr(v, "xyz"[len(shape(v)) % 3]))
    object.__setattr__(v, "z", 7.0)
    print(v, hash(v) == hash(V(v.x, v.y, 7.0)), v < V(3), {v} == {V(v.x, v.y, 7.0)})
print(shape(S(2)), shape(3))
try:
    object.__setattr__(S(), "q", 1)
except AttributeError:
    print("no slot")

