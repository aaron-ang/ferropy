from typing import Generic, Self, TypeVar

T = TypeVar("T")


class Node:
    def __init__(self, n: int) -> None:
        self.n = n
        self.next: Self | None = None

    def add(self, o: Self) -> Self:
        self.next = o
        return o

    def chain(self) -> int:
        t = self
        c = t.k()
        while (following := t.next) is not None:
            t = following
            c += t.k()
        return c + self.k()

    def k(self) -> int:
        return self.n

    @classmethod
    def mk(cls, o: Self) -> Self:
        r = cls(o.k())
        r.add(o)
        return r

    def many(self, xs: list[Self]) -> int:
        t = 0
        for x in xs:
            t += x.k()
        return t + self.k()


class Negated(Node):
    def k(self) -> int:
        return -self.n


one, two = Node(1), Negated(2)
print(one.add(two).k(), one.chain(), two.add(Negated(5)).k(), one.chain())
print(
    Node.mk(two).k(),
    Negated.mk(two).k(),
    Node.mk(two).chain(),
    Node.k(two),
    one.many([one, two]),
)


def last(x: Node, y: Node) -> int:
    return x.add(y).k()


print(last(Node(1), Negated(2)), last(Negated(1), Negated(2)))


class Base:
    n: int

    def __init__(self, n: int) -> None:
        self.n = n
        self.link: Self | None = None
        self.all: list[Self] = []

    def with_n(self, n: int) -> Self:
        r = self
        r.n = n
        return r

    @classmethod
    def make(cls, n: int) -> Self:
        return cls(n)

    @classmethod
    def pair(cls) -> tuple[Self, Self]:
        return cls(1), cls(2)

    def __add__(self, o: Self) -> Self:
        self.n += o.n
        return self

    def __eq__(self, o: object) -> bool:
        return isinstance(o, Base) and self.n == o.n

    def __lt__(self, o: Self) -> bool:
        return self.n < o.n

    def put(self, o: Self) -> None:
        self.link = o
        self.all.append(o)

    @property
    def me(self) -> Self:
        return self

    def pick(self, o: Self, first: bool) -> Self:
        return self if first else o


class Middle(Base):
    def only(self) -> str:
        return f"Middle{self.n}"

    def put(self, o: Self) -> None:
        super().put(o)
        print(o.only())


class Leaf(Middle):
    def only(self) -> str:
        return f"Leaf{self.n}"


b = Middle(3)
print(b.with_n(4).only(), Middle.make(5).only(), Leaf.make(6).only(), b.me.only())
x, y = Middle.pair()
print(x.only(), y.only(), (x + y).only(), x < y, x == y)
b.put(Leaf(9))
link = b.link
if link is not None:
    print(link.only())
print([z.only() for z in b.all])
print(b.pick(Leaf(8), False).only(), Leaf(1).pick(Leaf(2), True).only())


def join(p: Base, q: Base) -> Base:
    return p + q


print(
    join(Middle(1), Base(2)).n,
    join(Leaf(1), Middle(2)).n,
    Middle(1) < Base(2),
    Base(3) < Middle(2),
)


class Link(Generic[T]):
    def __init__(self, v: T) -> None:
        self.v = v
        self.next: Self | None = None

    def link(self, o: Self) -> Self:
        self.next = o
        return o

    def total(self) -> list[T]:
        out = [self.v]
        cur = self.next
        while cur is not None:
            out.append(cur.v)
            cur = cur.next
        return out


class Ints(Link[int]):
    def twice(self) -> int:
        return self.v * 2


m = Ints(1)
print(m.link(Ints(5)).twice(), m.total(), Link("a").link(Link("b")).total())


def linked(a: Link[int], b: Link[int]) -> int:
    return a.link(b).v


print(linked(m, Link(4)), linked(Link(4), m), m.total())
