from collections.abc import Callable, Iterable, Iterator
from typing import TypeVar


T = TypeVar("T")


class Store:
    def __init__(self) -> None:
        self.seen: list[int] = []

    def note[T: int](self, value: T, *rest: T) -> T:
        self.seen.append(value)
        for item in rest:
            self.seen.append(item)
        return value

    @classmethod
    def last[T](cls, items: list[T], fallback: T) -> T:
        return items[-1] if items else fallback

    @staticmethod
    def pairs[K, V](keys: Iterable[K], value: V) -> Iterator[tuple[K, V]]:
        for key in keys:
            yield key, value

    def apply(self, function: Callable[[int], int]) -> list[int]:
        return [function(n) for n in self.seen]

    def same(self, value: T) -> T:
        return value

    def each(self) -> Iterator["Item"]:
        for n in self.seen:
            yield Item(n)


class Item:
    def __init__(self, n: int) -> None:
        self.n = n

    def __del__(self) -> None:
        print("del", self.n)


def double(n: int) -> int:
    return n * 2


def items(count: int) -> Iterator[Item]:
    held = Item(0)
    try:
        for n in range(1, count):
            yield Item(n)
    finally:
        print("closing", held.n)


def loops(s: Store) -> None:
    for item in s.each():
        if item.n == 6:
            break
        print("item", item.n)
    print("after")
    for item in items(3):
        print("loop", item.n)
    g = items(5)
    for item in g:
        print("first", item.n)
        break
    del g
    print("closed")


def main() -> None:
    s = Store()
    print(s.note(4) + 1, s.note(5, 6, 7), s.note(True))
    print(s.last([1, 2], 3) == 2, Store.last(["a"], "b") == "a", Store.last([""], "z") == "")
    kept = Store.last([Item(2)], s.same(Item(2)))
    print(kept.n)
    for key, value in Store.pairs(["x", "y"], 1.5):
        print(key, value)
    for key, item in Store.pairs([1, 2], kept):
        print(key, item is kept)
    print(s.apply(double), s.apply(lambda n: n + 1))
    print(s.same(3), s.same("x"), s.same(kept) is kept)
    loops(s)


main()
