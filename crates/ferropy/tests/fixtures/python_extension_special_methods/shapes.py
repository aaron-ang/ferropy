from __future__ import annotations

from collections.abc import Iterator
from typing import Generic, TypeVar

from ferropy import export

@export
class Vec:
    def __init__(self, x: int, y: int) -> None:
        self.x = x
        self.y = y

    def __add__(self, other: Vec) -> Vec:
        return Vec(self.x + other.x, self.y + other.y)

    def __radd__(self, other: int) -> Vec:
        return Vec(self.x + other, self.y + other)

    def __iadd__(self, other: Vec) -> Vec:
        self.x += other.x
        self.y += other.y
        return self

    def __neg__(self) -> Vec:
        return Vec(-self.x, -self.y)

    def __abs__(self) -> int:
        return abs(self.x) + abs(self.y)

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Vec):
            return NotImplemented
        return self.x == other.x and self.y == other.y

    def __hash__(self) -> int:
        return hash((self.x, self.y))

    def __lt__(self, other: Vec) -> bool:
        return abs(self) < abs(other)

    def __repr__(self) -> str:
        return f"Vec({self.x}, {self.y})"


@export
def combine(a: Vec, b: Vec) -> Vec:
    c = a + b
    c += a
    return -c


@export
def smallest(items: list[Vec]) -> Vec:
    return sorted(items)[0]


@export
class Bag:
    def __init__(self, items: list[int]) -> None:
        self.items = items

    def __len__(self) -> int:
        return len(self.items)

    def __contains__(self, item: int) -> bool:
        return item in self.items

    def __getitem__(self, index: int) -> int:
        return self.items[index]

    def __setitem__(self, index: int, value: int) -> None:
        self.items[index] = value

    def __delitem__(self, index: int) -> None:
        self.items.pop(index)

    def __bool__(self) -> bool:
        return self.items != [0]

    def __int__(self) -> int:
        return sum(self.items)

    def __float__(self) -> float:
        return sum(self.items) / 2

    def __index__(self) -> int:
        return len(self.items)


@export
def use(bag: Bag) -> int:
    bag[0] = 9
    if 9 in bag and bag:
        return len(bag) + bag[0] + int(bag) + [0, 1, 2, 3][bag]
    return -1


T = TypeVar("T")


@export
class Stack(Generic[T]):
    def __init__(self) -> None:
        self.items: list[T] = []

    def push(self, item: T) -> None:
        self.items.append(item)

    def pop(self) -> T:
        return self.items.pop()

    def __len__(self) -> int:
        return len(self.items)

    def __getitem__(self, index: int) -> T:
        return self.items[index]


@export
class IntStack(Stack[int]):
    def total(self) -> int:
        return sum(self.items)


@export
def drain(stack: Stack[int]) -> int:
    n = 0
    while len(stack):
        n += stack.pop()
    return n


@export
class Countdown:
    def __init__(self, n: int) -> None:
        self.n = n

    def __iter__(self) -> Countdown:
        return self

    def __next__(self) -> int:
        if self.n <= 0:
            raise StopIteration
        self.n -= 1
        return self.n


@export
class Shelf:
    def __init__(self, items: list[str]) -> None:
        self.items = items

    def __iter__(self) -> Iterator[str]:
        return iter(self.items)


@export
def total(c: Countdown) -> int:
    n = 0
    for x in c:
        n += x
    return n


@export
def join(shelf: Shelf) -> str:
    return "-".join(shelf)


@export
def step(c: Countdown) -> int:
    return next(c)


@export
class Scale:
    def __init__(self, factor: int) -> None:
        self.factor = factor

    def __call__(self, n: int, shift: int = 0) -> int:
        return n * self.factor + shift


@export
def scaled(scale: Scale, n: int) -> int:
    return scale(n) + scale(n, shift=1)


@export
class Guard:
    def __init__(self) -> None:
        self.log: list[str] = []

    def __enter__(self) -> list[str]:
        self.log.append("enter")
        return self.log

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: object
    ) -> bool:
        self.log.append("exit" if kind is None else str(error))
        return True
