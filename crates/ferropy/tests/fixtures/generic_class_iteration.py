from __future__ import annotations

from collections.abc import Iterable, Iterator
from typing import Generic, TypeVar

T = TypeVar("T")
C = TypeVar("C")


class Node(Generic[T]):
    __slots__ = ("next", "v")

    def __init__(self, v: T, next: Node[T] | None = None) -> None:
        self.v = v
        self.next = next


class Linked(Generic[T]):
    def __init__(self, items: Iterable[T] = ()) -> None:
        self.head: Node[T] | None = None
        self.size = 0
        for x in items:
            self.push(x)

    def push(self, v: T) -> Linked[T]:
        self.head = Node(v, self.head)
        self.size += 1
        return self

    def walk(self) -> Iterator[T]:
        node = self.head
        while node is not None:
            yield node.v
            node = node.next

    def index(self, v: T) -> int:
        i = 0
        for x in self.walk():
            if x == v:
                return i
            i += 1
        return -1

    def __str__(self) -> str:
        return f"<{[str(x) for x in self.walk()]}>"


class Counter(Linked[C]):
    def __init__(self) -> None:
        super().__init__()
        self.seen: dict[C, int] = {}

    def push(self, v: C) -> Counter[C]:
        self.seen[v] = self.seen.get(v, 0) + 1
        super().push(v)
        return self

    def best(self) -> C | None:
        best: C | None = None
        for k, n in self.seen.items():
            if best is None or n > self.seen[best]:
                best = k
        return best


l = Linked([1, 2, 3])
print(l, 1, l.index(1), l.index(9))
t = 0
for x in l.push(4).push(5).walk():
    t += x
print(t)
c: Counter[str] = Counter()
c.push("a").push("b").push("b")
print(c.best(), c, c.size)
b = c.best()
if b is not None:
    print(b + "!")
w: Linked[float] = Linked([1, 2.5])
print([x * 2 for x in w.walk()])
print("end")


class Stack(Generic[T]):
    def __init__(self, items: list[T]) -> None:
        self.items = items

    def __getitem__(self, index: int) -> T:
        return self.items[index]

    def __iter__(self) -> Iterator[T]:
        yield from self.items


stack = Stack([(1, 2), (3, 4)])
for left, right in stack:
    print(left, right)
((low, high), last) = stack
print(low, high, last, stack[0])
