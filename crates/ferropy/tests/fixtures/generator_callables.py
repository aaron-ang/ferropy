from collections.abc import Callable, Generator, Iterator
from typing import TypeVar

T = TypeVar("T")
K = TypeVar("K")
F = TypeVar("F", bound=Callable[..., object])


def keep(f: F) -> F:
    return f


def traced(f: Callable[[int], Iterator[int]]) -> Callable[[int], Iterator[int]]:
    def wrapper(n: int) -> Iterator[int]:
        print("call", n)
        yield from f(n)
        print("end", n)

    return wrapper


def listed(f: Callable[[Iterator[int]], int]) -> Callable[[Iterator[int]], list[int]]:
    def wrapper(xs: Iterator[int]) -> list[int]:
        return [f(xs), f(xs)]

    return wrapper


@keep
def kept(n: int) -> Iterator[int]:
    yield n


@traced
def count(n: int) -> Iterator[int]:
    while n:
        yield n
        n -= 1


@listed
def step(xs: Iterator[int]) -> int:
    return next(xs, 0)


class Reader:
    def __init__(self, items: Generator[int]) -> None:
        self.total = sum(items)


class Keeper:
    def __init__(self, pairs: Iterator[tuple[int, int]]) -> None:
        self.pairs = pairs

    @keep
    def items(self) -> Iterator[int]:
        for a, b in self.pairs:
            yield a + b

    def method(self) -> Iterator[int]:
        yield from self.items()


class Count:
    def __call__(self, n: int) -> Iterator[int]:
        yield from range(n)


def identity(x: T) -> T:
    return x


def apply(f: Callable[[T], K], x: T) -> K:
    return f(x)


def go(f: Callable[[], Iterator[int]]) -> int:
    return sum(f())


def ticks() -> Iterator[int]:
    yield 1
    yield 2


def total(xs: Iterator[int]) -> int:
    return sum(xs)


class Holder:
    def __init__(self) -> None:
        self.f: Callable[[], Iterator[int]] = ticks


def outer() -> Iterator[int]:
    items = None

    def inner() -> None:
        nonlocal items
        items = (x for x in [1, 2])

    print(items is None)
    inner()
    held: Iterator[int] | None = items
    return iter([9]) if held is None else held


def reset() -> None:
    global numbers
    numbers = None


def body() -> None:
    f = count
    print(list(f(2)), list(kept(4)))


body()
print(step(iter([3, 4, 5])))
kinds = [Reader]
print(kinds[0](n for n in [1, 2]).total)
pairs = zip(range(4), range(4))
keeper = Keeper(pairs)
print(next(pairs), list(keeper.method()))
method = Keeper(zip([1], [2])).items
print(list(method()), list(method()))
callers: list[Callable[[int], Iterator[int]]] = [Count(), count, kept]
print([list(caller(2)) for caller in callers])
print(list(identity(x for x in [1])), list(apply(count, 1)), apply(total, iter([1, 2])))
fs: dict[str, Callable[[], Iterator[int]]] = {"a": ticks}
print(list(fs["a"]()), list(Holder().f()), go(ticks))
taker = go
print(taker(lambda: iter([5])))
numbers: Iterator[int] | None = (x for x in [1, 2])
started = numbers
print(started is None or next(started))
reset()
print(numbers is None, list(outer()))
print([total(it) for it in map(kept, [1, 2])], list(map(total, [kept(3), ticks()])))
