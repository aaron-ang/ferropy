from typing import Callable, Generic, Iterator, TypeVar

T = TypeVar("T")


class Oops(Exception):
    def __init__(self, k: int) -> None:
        super().__init__(k)
        self.k = k

    def __call__(self, n: int) -> int:
        return n + self.k


class Box(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def get(self) -> T:
        return self.item

    def __call__(self, other: T) -> T:
        print("box", self.item)
        return other


class Counter:
    def __init__(self) -> None:
        self.n = 0

    def __call__(self) -> None:
        self.n += 1

    def tick(self, by: int = 1) -> int:
        self.n += by
        return self.n

    def __len__(self) -> int:
        return self.n


def twice(f: Callable[[], None]) -> None:
    f()
    f()


def run(f: Callable[[int], int]) -> int:
    return f(1)


def compose(f: Callable[[int], int], g: Callable[[int], int]) -> Callable[[int], int]:
    return lambda n: f(g(n))


def lazy(f: Callable[[int], int], n: int) -> Iterator[int]:
    for i in range(n):
        yield f(i)


def rec(f: Callable[[int], int], n: int) -> int:
    if n == 0:
        return 0
    return f(n) + rec(f, n - 1)


c = Counter()
twice(c)
print(c.n, run(c.tick), run(c.tick))
cb: Callable[[], None] = c
cb()
print(c.n, bool(cb), "t" if cb else "f")
empty: Callable[[], None] = Counter()
print("t" if empty else "f", not empty)
print(run(Oops(4)), list(map(Oops(5), [1, 2])))
k: Callable[[int], int] = Oops(9)
print(k(1), repr(k), str(k))
print(run(Box(3)), list(map(Box("a"), ["x"])))
print(compose(Oops(1), c.tick)(5))
print(list(lazy(Oops(2), 3)), list(lazy(c.tick, 2)))
print(rec(Oops(1), 3), rec(c.tick, 2))
b = Box(5)
get = b.get
print(get(), sorted([3, 1], key=Oops(1)))


def outer(n: int) -> Callable[[int], int]:
    o = Oops(n)

    def inner(m: int) -> int:
        return run(o) + m

    return inner


print(outer(3)(4))
ops: dict[str, Callable[[int], int]] = {"a": Oops(1), "b": c.tick, "c": abs}
for name, op in ops.items():
    print(name, op(2))
opt: Oops | None = Oops(2) if c.n else None
if opt:
    print(run(opt), sorted([2, 1], key=opt))
try:
    ops["b"](n=1)  # type: ignore
except TypeError:
    print("bad")
