from collections.abc import Callable, Generator, Iterator
from typing import TypeVar

T = TypeVar("T")


class Count:
    def __init__(self, stop: int) -> None:
        self.at = 0
        self.stop = stop

    def __iter__(self) -> "Count":
        return self

    def __next__(self) -> int:
        if self.at == self.stop:
            raise StopIteration
        self.at += 1
        return self.at

    def __repr__(self) -> str:
        return f"Count({self.at})"


class Falsy(Count):
    def __bool__(self) -> bool:
        print("bool")
        return False


def numbers(name: str, stop: int = 3) -> Iterator[int]:
    try:
        for i in range(stop):
            yield i
    finally:
        print("closed", name)


def echo(name: str) -> Generator[int, int, str]:
    total = 0
    while total < 10:
        total += yield total
    return name


def maybe(flag: bool) -> Iterator[int] | None:
    return numbers("maybe") if flag else None


def optional() -> None:
    it = maybe(True)
    if it is not None:
        print(next(it))
    if it:
        print(next(it))
    it = None
    print("dropped", it)
    print(maybe(False))
    other: Iterator[int] | None = None
    print(other is None, bool(other))
    other = iter([1, 2])
    print(other is None, bool(other), next(other), list(other))


def union(x: Iterator[int] | int | list[int]) -> int:
    if isinstance(x, int):
        return x
    if isinstance(x, list):
        return len(x) * 100
    return sum(x)


def loop(x: Iterator[int] | list[int]) -> list[int]:
    out = []
    for item in x:
        out.append(item)
    a, *rest = x if isinstance(x, list) else [9]
    return out + rest + [a]


def anything(x: object) -> str:
    return type(x).__name__


class Holder:
    shared: Iterator[int] = iter(range(5))

    def __init__(self, source: Iterator[int]) -> None:
        self.source = source
        self.spare: Iterator[int] | None = None

    def step(self) -> int:
        return next(self.source)

    def items(self) -> Iterator[int]:
        yield from self.source

    def later(self) -> Callable[[], Iterator[int]]:
        return self.items


def first(xs: list[T]) -> T:
    return xs[0]


def main() -> None:
    optional()
    print(union(3), union([1, 2]), union(iter([4, 5])), union(n for n in range(4)), union(Count(3)))
    print(loop([1, 2]), loop(numbers("loop")), loop(Count(2)))
    for value in (numbers("n"), iter([1]), iter((1,)), iter({1}), iter({1: 2}), iter("é"), iter(b"a"),
                  iter(range(3)), zip([1], [2]), enumerate([1]), map(str, [1]), filter(None, [1]),
                  reversed([1]), reversed((1,)), Count(1), iter({1: 2}.values()), iter({1: 2}.items()),
                  reversed({1: 2}), (n for n in [1])):
        print(anything(value))
    xs: list[Iterator[int]] = [numbers("a"), Count(4), iter([7, 8])]
    print([next(x) for x in xs], xs[1])
    print(xs[0] is xs[0], xs[0] == xs[1], xs[0] in xs, xs.index(xs[2]))
    a = first(xs)
    print(a is xs[0], next(a), len({xs[0], a, xs[1]}))
    xs.pop(0)
    print("popped")
    del a
    print("deleted")
    table = {"e": echo("one"), "f": echo("two")}
    for key, generator in table.items():
        next(generator)
        print(key, generator.send(4))
    try:
        table["e"].send(8)
    except StopIteration as stop:
        result: str = stop.value
        print("stop", result)
    table.clear()
    holder = Holder(numbers("holder"))
    print(holder.step(), Holder.shared is holder.shared, next(holder.shared))
    spare = holder.later()()
    print(next(spare))
    holder.spare = spare
    pass
    source = Falsy(2)
    held: Iterator[int] = source
    if held:
        print("never")
    print(bool(held), "x" if source else "y")
    holder.source = source
    print(holder.step(), source, f"{source!r:>10}")
    holder.spare = None
    print("end")
    makers: list[Callable[[str], Iterator[int]]] = [numbers, lambda name: iter([len(name)])]
    for make in makers:
        print(list(make("made")))
    takers: dict[str, Callable[[Iterator[int]], int]] = {"sum": lambda it: sum(it), "next": lambda it: next(it)}
    print(takers["sum"](numbers("taken")), takers["next"](Count(3)))
    nested = [[n * m for m in range(2)] for n in range(2)]
    lazies = [(n * m for m in range(3)) for n in range(3)]
    print(nested, [list(g) for g in lazies])
    pair = (iter([1, 2, 3]), 5)
    it, five = pair
    print(next(it), next(pair[0]), five)
    print(1 in pair[0], 3 in iter([1, 3]))


main()
