from collections.abc import Callable, Generator, Iterable, Iterator
from typing import Generic, TypeVar

T = TypeVar("T")
U = TypeVar("U")


def count(n: int) -> Generator[int]:
    while n:
        yield n
        n -= 1


class Pipe(Generic[T]):
    def __init__(self, source: Iterator[T]) -> None:
        self.source = source
        self.squares = (x for x in self.source)

    def map(self, f: Callable[[T], U]) -> "Pipe[U]":
        return Pipe(f(x) for x in self.source)

    @property
    def items(self) -> Iterator[T]:
        return self.source

    @staticmethod
    def of(*xs: int) -> "Pipe[int]":
        return Pipe(iter(xs))

    def __iter__(self) -> Iterator[T]:
        return self.source


class Bad(Exception):
    def __init__(self, it: Iterator[int]) -> None:
        super().__init__("bad", it)
        self.it = it


def default(it: Iterator[int] = iter([1, 2, 3])) -> int:
    return next(it, -1)


def total(xs: Iterable[int]) -> int:
    return sum(xs)


def pick(which: int, *its: Iterator[int]) -> Iterator[int]:
    return its[which]


def flat(its: list[Iterator[int]]) -> Iterator[int]:
    for it in its:
        yield from it


def same(x: T) -> T:
    return x


def maybe(it: Iterator[int] | None) -> Iterator[int]:
    if it is None:
        yield 0
    else:
        yield from it


def round_robin(its: list[Iterator[int]]) -> list[int]:
    out: list[int] = []
    while its:
        its = [it for it in its if (x := next(it, None)) is not None and (out.append(x) or True)]
    return out


print(list(Pipe(count(3)).map(lambda x: x * 2).map(str).items))
print(list(Pipe.of(4, 5)), sum(Pipe.of(1, 2).squares))
try:
    raise Bad(count(2))
except Bad as bad:
    print(list(bad.it), len(bad.args))
print([default() for _ in range(5)], default(count(1)))
its = [count(2), count(3)]
print(total(its[0]), total(its[1]), total(its[1]))
print(list(pick(1, count(1), count(2))))
print(list(flat([count(2), iter([9])])))
print(next(same(count(4))), list(maybe(None)), list(maybe(count(1))))
print(round_robin([count(2), count(4)]))
heads = {name: next(it) for name, it in {"a": count(2), "b": count(3)}.items()}
print(heads)
grouped = [iter([1, 2, 3, 4])] * 2
print(list(zip(grouped[0], grouped[1])))
print(max([count(3)], key=lambda it: next(it)) is None)
print([list(it) for it in sorted([count(3), count(1)], key=lambda it: next(it))])
print("generator" in repr(count(1)), "zip" in f"{zip([1])}", str(iter([1])) != "")
state: dict[str, Iterator[int] | int | None] = {"it": count(2), "n": 1, "none": None}
for key, value in state.items():
    if value is None:
        print(key, "none")
    elif isinstance(value, int):
        print(key, value + 1)
    else:
        print(key, list(value))
g = count(5)
print(next(g), g.gi_running if False else "", next(g))
(first, second), third = (count(1), count(2)), count(3)
print(list(first), list(second), list(third))
queue = [count(1)]
while queue:
    it = queue.pop()
    for n in it:
        if n < 2 and len(queue) < 2:
            print("queue", n)
fn: Callable[[int], Iterator[int]] | None = None
print(fn is None)
fn = count
print(list(fn(2)))
print(any(it for it in [count(1)]), all([count(1), iter([])]))
