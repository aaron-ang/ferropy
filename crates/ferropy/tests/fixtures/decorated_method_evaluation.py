from collections.abc import Callable
from typing import TypeVar

F = TypeVar("F")

log: list[str] = []


def note(text: str) -> "Callable[[Callable[[A, int], int]], Callable[[A, int], int]]":
    log.append("make " + text)

    def wrap(function: "Callable[[A, int], int]") -> "Callable[[A, int], int]":
        log.append("wrap " + text)
        return function

    return wrap


def default() -> int:
    log.append("default")
    return 7


def shared(function: F) -> F:
    log.append("shared")
    return function


class A:
    start = default()

    @note("one")
    @note("two")
    def run(self, value: int = default()) -> int:
        if value < 0:
            raise ValueError("negative")
        return value

    between = default()

    @shared
    def keep(self, first: int, *rest: int, last: int = 3) -> list[int]:
        return [first, *rest, last]

    @shared
    def _private(self) -> str:
        return "private"

    @shared
    def __hidden(self) -> str:
        return "hidden"

    def show(self) -> str:
        return self._private() + self.__hidden()

    def __del__(self) -> None:
        log.append("del")


class B(A):
    def keep(self, first: int, *rest: int, last: int = 4) -> list[int]:
        return [last, *rest, first]


a = A()
print(a.run(3), a.keep(1), a.keep(1, 2, 3), a.show())
try:
    a.run(-1)
except ValueError as error:
    print("caught", error)
items: list[A] = [a, B()]
for item in items:
    print(item.keep(5, 6))
print(A.keep(items[1], 8, 9))
print(A().keep(4))
print(log)
