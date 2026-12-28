from collections.abc import Iterable, Iterator


class Count:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0

    def __iter__(self) -> "Count":
        return self

    def __next__(self) -> int:
        if self.i >= self.n:
            raise StopIteration
        self.i += 1
        return self.i


class Cursor:
    def __init__(self, words: list[str]) -> None:
        self.words = words
        self.pos = 0

    def __iter__(self) -> "Cursor":
        return self

    def __next__(self) -> str:
        if self.pos >= len(self.words):
            raise StopIteration
        self.pos += 1
        return self.words[self.pos - 1]


class Words:
    def __init__(self, words: list[str]) -> None:
        self.words = words

    def __iter__(self) -> Cursor:
        return Cursor(self.words)


class Gen:
    def __init__(self, n: int) -> None:
        self.n = n

    def __iter__(self) -> Iterator[int]:
        for i in range(self.n):
            yield i * 10


class Flags:
    def __iter__(self) -> Iterator[bool]:
        yield True
        yield False


class Base:
    def __init__(self, n: int) -> None:
        self.n = n

    def __iter__(self) -> Iterator[int]:
        for i in range(self.n):
            yield i


class Doubled(Base):
    def __iter__(self) -> Iterator[int]:
        for i in super().__iter__():
            yield i * 2


class Shifted(Base):
    def __iter__(self) -> Iterator[int]:
        for i in range(self.n):
            yield i + 100


class Skipper:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0

    def __iter__(self) -> "Skipper":
        return self

    def __next__(self) -> int:
        if self.i >= self.n:
            raise StopIteration
        self.i += 1
        seen = len([_ for _ in Count(self.i)])
        return seen


class Names:
    def __iter__(self) -> Iterator[str]:
        yield "m"
        yield "n"


class Tuples:
    def __init__(self) -> None:
        self.pairs = [(1, "a"), (2, "b")]

    def __iter__(self) -> Iterator[tuple[int, str]]:
        yield from self.pairs


class Point:
    def __init__(self, x: int) -> None:
        self.x = x


class Points:
    def __iter__(self) -> Iterator[Point]:
        for i in range(2):
            yield Point(i)


def total(values: Iterable[int]) -> int:
    result = 0
    for value in values:
        result += value
    return result


def first_of(values: Iterable[str]) -> str:
    for value in values:
        return value
    return "none"


def relay(source: Gen) -> Iterator[int]:
    yield from source
    yield -1


class Echo:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0

    def __iter__(self) -> "Echo":
        return self

    def __next__(self) -> int:
        if self.i >= self.n:
            raise StopIteration
        self.i += 1
        if self.i == 1:
            inner = [v for v in self]
            return 100 + len(inner)
        return self.i


class Wrap:
    def __init__(self, n: int) -> None:
        self.echo = Echo(n)

    def __iter__(self) -> Iterator[int]:
        for v in self.echo:
            yield v
        yield -1


def main() -> None:
    print("echo", [v for v in Echo(3)])
    for v in Wrap(2):
        print("wrap", v)
    for x in Count(3):
        print("count", x)
    for w in Words(["a", "b"]):
        print("word", w)
    for g in Gen(3):
        if g == 10:
            continue
        if g == 20:
            break
        print("gen", g)
    else:
        print("not reached")
    for g in Gen(1):
        print("else", g)
    else:
        print("else clause")

    print([c for c in Count(4)])
    print([w + "!" for w in Words(["x", "y"])])
    print([c * 2 for c in Gen(3)])
    print(sorted([c for c in Count(2)]))
    print(total(c for c in Gen(3)))
    print(2 in Count(3), 9 in Count(3), 2 in Gen(3), 1 in Gen(3))
    print("b" in Words(["a", "b"]), "z" in Words(["a"]))
    print(True in Flags(), None in [None], 1 in Flags())

    a, b = Count(2)
    print("unpack", a, b)
    c, *rest = Count(4)
    print("star", c, rest)
    *head, tail = Gen(3)
    print("head", head, tail)
    print("starred", [*Words(["p", "q"])])
    print("pairs", [*Tuples()])
    print("points", [p.x for p in Points()])

    print("total", total(Count(4)), total(Gen(3)))
    print("first", first_of(Names()))
    print("relay", [v for v in relay(Gen(2))])
    print("set", sorted(set(Gen(3))))
    print("tuples", [(n, s) for n, s in Tuples()])
    print("flags", [f for f in Flags()])
    print("skip", [s for s in Skipper(3)])

    for d in Doubled(3):
        print("doubled", d)
    for s in Shifted(2):
        print("shifted", s)
    base: Base = Doubled(2)
    print("base", [v for v in base])

    outer = Count(2)
    for i in outer:
        for j in Gen(2):
            print("nested", i, j)

    for i in Count(2):
        for j in Count(2):
            print("pair", i, j)


class Starts:
    def __init__(self, n: int) -> None:
        self.n = n
        self.starts = 0

    def __iter__(self) -> Iterator[int]:
        self.starts += 1
        print("iter", self.starts)
        for i in range(self.n):
            yield i


class Stepper:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0
        self.passes = 0

    def __iter__(self) -> "Stepper":
        self.passes += 1
        print("pass", self.passes)
        return self

    def __next__(self) -> int:
        if self.i >= self.n:
            raise StopIteration
        self.i += 1
        return self.i


class Tag:
    def __eq__(self, other: object) -> bool:
        return False


class Bag:
    def __init__(self) -> None:
        self.tag = Tag()

    def __iter__(self) -> Iterator[Tag]:
        yield self.tag


class Parent:
    def __iter__(self) -> Iterator[int]:
        yield 1


class Child(Parent):
    def __iter__(self) -> Stepper:
        return Stepper(2)


class Ticker:
    def __init__(self) -> None:
        self.left = 2

    def __iter__(self) -> "Ticker":
        return self

    def __next__(self) -> int:
        if self.left == 0:
            raise StopIteration
        self.left -= 1
        return self.left

    def __del__(self) -> None:
        print("released ticker")


def count_up(values: Iterator[int]) -> int:
    total_up = 0
    for v in values:
        total_up += v
    return total_up


def twice(values: Iterable[int]) -> tuple[list[int], list[int]]:
    first: list[int] = []
    for v in values:
        first.append(v)
    second: list[int] = []
    for v in values:
        second.append(v)
    return first, second


def walk(p: Parent) -> list[int]:
    out: list[int] = []
    for v in p:
        out.append(v)
    return out


def extra() -> None:
    print("up", count_up(Stepper(3)), count_up(Count(4)))
    print("twice", twice(Starts(2)))
    print("twice gen", twice(Gen(2)))
    print("twice stepper", twice(Stepper(2)))
    stepper = Stepper(2)
    print("stepped", count_up(stepper), count_up(stepper), stepper.passes)
    print("min max", min(Starts(3)), max(Starts(3)))
    print("sorted", sorted(Stepper(3)))
    print("family", walk(Parent()), walk(Child()))

    bag = Bag()
    print("identity", bag.tag in bag, Tag() in bag)

    xs = [0, 1, 2]
    xs += Starts(2)
    print("extend", xs)
    xs[0:1] = Starts(3)
    print("slice", xs)
    ys = [9, 9, 9, 9]
    ys[::2] = Starts(2)
    print("extended", ys)

    for t in Ticker():
        print("tick", t)
    else:
        print("ticker done")
    print("end", [*Ticker()])


class Ones:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0

    def __iter__(self) -> "Ones":
        return self

    def __next__(self) -> int:
        if self.i >= self.n:
            raise StopIteration
        self.i += 1
        return self.i


class Items:
    def __init__(self) -> None:
        self.items = [1, 2, 3]

    def values(self) -> Iterator[int]:
        return iter(self.items)


def upto(n: int) -> Iterator[int]:
    for i in range(n):
        yield i


def builtin_iteration() -> None:
    o = Ones(3)
    print("next", next(o), next(o, -1), next(o, -1), next(o, -1))
    it = iter(Ones(2))
    print("iter", next(it), next(it, 0), next(it, 0))
    values = Items().values()
    print("values", next(values), next(values, 0))
    for v in values:
        print("rest", v)
    g = (x * x for x in [2, 3, 4])
    print("gen", next(g), next(g, 0))
    for v in g:
        print("gen rest", v)
    u = upto(2)
    print("upto", next(u), next(u, 0), next(u, 0))
    total = 0
    for v in iter([4, 5, 6]):
        total += v
    print("total", total)
    pair = iter((1, 2))
    print("pair", next(pair) + next(pair, 0))
    print("dict", next(iter({"a": 1})), next(iter("ab")), next(iter(b"cd")))
    ratio: float = next(iter([1.5]))
    print("numbers", ratio + 1, next(iter([True])), next(iter([False]), None))
    print("default", next(upto(0), 2.5), next(iter([None, 4]), 1))
    try:
        next(Ones(0))
    except StopIteration:
        print("stop")
    try:
        next(upto(0))
    except StopIteration:
        print("gen stop")


main()
extra()
builtin_iteration()
