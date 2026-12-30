from collections.abc import Callable, Iterator
from typing import Self


class A:
    def __init__(self, n: int) -> None:
        self.n = n
        self.next: Self | None = None

    def k(self) -> int:
        return self.n

    def last(self) -> Self:
        while (following := self.next) is not None:
            self = following
        return self

    def total(self) -> int:
        t = self.k()
        while (following := self.next) is not None:
            self = following
            t += self.k()
        return t

    def __lt__(self, o: Self) -> bool:
        self, o = o, self
        return o.k() < self.k()

    def __str__(self) -> str:
        if (following := self.next) is not None:
            self = following
        return f"A{self.k()}"

    def __len__(self) -> int:
        if (following := self.next) is not None:
            self = following
        return self.n

    @property
    def tail(self) -> Self:
        if (following := self.next) is not None:
            self = following
        return self

    @tail.setter
    def tail(self, o: Self) -> None:
        if (following := self.next) is not None:
            self = following
        self.next = o

    def deep(self) -> int:
        t = self.k()
        if (following := self.next) is not None:
            self = following
        return t + self.k()

    def apply(self, f: Callable[[Self], int]) -> int:
        return f(self)

    def both(self, f: Callable[[Self, Self | None], int]) -> int:
        return f(self, self.next) + self.apply(f=lambda s: s.k())

    def again(self, f: Callable[[Self], int]) -> int:
        return self.apply(f) + self.apply(lambda s: f(s))

    def map(self, f: Callable[[Self], Self]) -> Self:
        return f(f(self))


class B(A):
    def k(self) -> int:
        return -self.n

    def b(self) -> int:
        return self.n * 2


class C(B):
    def k(self) -> int:
        return super().k() * 100

    def last(self) -> Self:
        return super().last()


class D(C):
    def k(self) -> int:
        return 7


def dbl(x: B) -> int:
    return x.b()


def two(x: B, y: B | None) -> int:
    return x.b() + (0 if y is None else y.b())


def same(x: B) -> B:
    print("same", x.b())
    return x


a, b, c, d = A(1), B(2), C(3), D(4)
a.next = b
b.next = c
c.next = d
for x in [a, b, c, d]:
    print(x.last().k(), x.total(), str(x), len(x), x.tail.k(), x.deep(), x < a, a < x)
d.tail = D(9)
c.tail = D(8)
print(a.total(), c.last().n, d.last().n)
print(
    b.apply(dbl),
    b.apply(lambda z: z.b()),
    b.both(two),
    b.both(lambda p, q: p.b()),
    b.again(dbl),
)
print(b.map(same).b())
stored = [dbl]
print(b.apply(stored[0]), c.again(stored[0]))
print(C.last(c).n, A.last(a).n)


class Item:
    def __init__(self, n: int) -> None:
        self.n = n
        self.next: Self | None = None

    def walk(self) -> Iterator[int]:
        yield self.n
        while (following := self.next) is not None:
            self = following
            yield self.n

    def safe(self) -> int:
        try:
            if (following := self.next) is not None:
                self = following
            if self.n == 2:
                raise ValueError("x")
        except ValueError as e:
            print(e, self.n)
        finally:
            print("fin", self.n)
        return self.n

    def loop(self, xs: list[Self]) -> int:
        t = 0
        for self in xs:
            t += self.n
        return t + self.n


class Pair(Item):
    pass


p, q, r = Item(1), Pair(2), Pair(3)
p.next = q
q.next = r
for i in p.walk():
    print(i)
print(p.safe(), q.safe(), p.loop([p, q]), q.loop([q, r]))


class Base:
    def __init__(self, n: int) -> None:
        self.n = n

    def opt(self, f: Callable[[Self | None], int]) -> int:
        return f(self) + f(None)

    def one(self, f: Callable[[Self | None], int]) -> int:
        return self.opt(f)

    def mk(self, f: Callable[[], Self]) -> Self:
        return f()


class Derived(Base):
    def b(self) -> int:
        return self.n * 2


def maybe(x: Derived | None) -> int:
    return 0 if x is None else x.b()


print(
    Derived(2).opt(maybe),
    Derived(2).one(maybe),
    Derived(3).opt(lambda x: 1 if x is None else x.b()),
    Derived(1).mk(lambda: Derived(4)).b(),
)
