# Compares, orders, hashes and prints objects of dataclasses that inherit from each
# other, for every combination of the options of `field`.
from __future__ import annotations

from dataclasses import KW_ONLY, InitVar, dataclass, field

calls: list[str] = []


def fresh() -> list[int]:
    calls.append("fresh")
    return [7]


class Mixin:
    label = "mixin"

    def double(self) -> str:
        return self.label * 2


@dataclass(order=True, unsafe_hash=True)
class Options:
    plain: int = 0
    r: int = field(default=0, repr=False)
    c: int = field(default=0, compare=False)
    h: int = field(default=0, hash=False)
    n: int = field(default=0, hash=None)
    rc: int = field(default=0, repr=False, compare=False)
    rh: int = field(default=0, repr=False, hash=False)
    ch: int = field(default=0, compare=False, hash=True)
    cf: int = field(default=0, compare=False, hash=False)
    rch: int = field(default=0, repr=False, compare=False, hash=True)


@dataclass(order=True, unsafe_hash=True)
class Same(Options):
    pass


@dataclass(order=True, unsafe_hash=True)
class More(Options):
    c: int = 0
    last: int = field(default=0, init=False)


@dataclass
class NoHash(Options):
    pass


@dataclass(eq=False)
class Inherits(Options):
    extra: int = 1


class Plain(Options):
    pass


def options() -> list[Options]:
    found: list[Options] = []
    found.extend([Options(), Same(), More(), NoHash(), Inherits(), Plain()])
    for value in (1, 2):
        found.extend([Options(value), Same(value), More(value), NoHash(value)])
        found.extend([Options(r=value), More(r=value), Plain(r=value)])
        found.extend([Options(c=value), More(c=value), Plain(c=value)])
        found.extend([Options(h=value), Same(h=value), Inherits(h=value)])
        found.extend([Options(n=value), Options(rc=value), Options(rh=value)])
        found.extend([Options(ch=value), Options(cf=value), Options(rch=value)])
        found.extend([Inherits(extra=value), Plain(ch=value), Plain(value)])
    return found


def hashed(value: object) -> str:
    try:
        return "same" if hash(value) == hash(value) else "other"
    except TypeError:
        return "TypeError"


def ordered(a: Options, b: Options) -> str:
    try:
        return f"{a < b} {a <= b} {a > b} {a >= b}"
    except TypeError:
        return "TypeError"


def compare_options() -> None:
    objects = options()
    for a in objects:
        print(a, hashed(a))
        for b in objects:
            equal = a == b
            # Only equal hashes of equal objects are specified.
            hashes = ""
            if equal and hashed(a) == hashed(b) == "same" and a.ch == b.ch and a.rch == b.rch:
                hashes = str(hash(a) == hash(b))
            print(equal, a != b, ordered(a, b), hashes)


@dataclass
class Base:
    x: int
    scale: InitVar[int]
    y: int = 2
    tags: list[int] = field(default_factory=fresh)
    total: int = field(init=False)

    def __post_init__(self, scale: int) -> None:
        self.total = (self.x + self.y) * scale
        calls.append(f"base {scale}")

    def area(self) -> int:
        return self.x * self.y


@dataclass
class Derived(Mixin, Base):
    y: int = 5
    z: float = 1.5
    _: KW_ONLY
    name: InitVar[str] = "name"
    count: int = field(init=False, default=3)

    def __post_init__(self, scale: int, name: str) -> None:
        super().__post_init__(scale)
        self.label = name
        calls.append(f"derived {name}")

    def area(self) -> int:
        return -super().area()


class Undecorated(Derived):
    y = 9


@dataclass
class Counted:
    x: int
    scale: InitVar[int]
    items: list[int] = field(default_factory=list)

    def __post_init__(self, scale: int) -> None:
        self.items.append(scale)


class Initialized(Counted):
    def __init__(self, x: int) -> None:
        super().__init__(x, 10)
        self.own = x


@dataclass(frozen=True)
class Point:
    """A point."""

    x: int
    y: int = 0


@dataclass(frozen=True)
class Point3(Point):
    """A point with a height."""

    z: int = 0


def show(item: Base) -> None:
    print(item, item.x, item.y, item.tags, item.total, item.area())
    if isinstance(item, Derived):
        print(item.z, item.count, item.label, item.double(), item.name)
    print(calls)
    calls.clear()


def points() -> None:
    found: list[Point] = [Point(1), Point3(1), Point(1, 2), Point3(1, 2), Point3(1, 2, 3)]
    for a in found:
        for b in found:
            print(a, b, a == b, a != b, len({a, b}))


def main() -> None:
    compare_options()
    show(Base(1, 2))
    show(Base(1, scale=2, y=3, tags=[]))
    show(Derived(1, 2))
    show(Derived(1, 2, 3, [4], 5.5, name="other"))
    show(Undecorated(1, 2))
    show(Undecorated(1, 2, tags=[1], name="u"))
    print(Initialized(4), Initialized(4).own)
    print(Base(1, 2) == Derived(1, 2), Derived(1, 2) == Undecorated(1, 2, 5))
    print(Undecorated(1, 2) == Undecorated(1, 2), Initialized(4) == Initialized(4))
    print(Base.y, Derived.y, Undecorated.y, Derived.count, Derived.name, Derived.label)
    first, second = Base(1, 2), Base(1, 2)
    first.tags.append(8)
    print(first, second, first == second, len(calls))
    points()


main()
