from collections.abc import Callable
from typing import TypeVar

F = TypeVar("F")
S = TypeVar("S")


def run(function: Callable[[int], int]) -> Callable[[int], int]:
    print(function(2))
    return function


def wrong(function: "Callable[[A, object], int]") -> "Callable[[A, object], int]":
    return function


def lie(function: Callable[[S, int], int]) -> Callable[[S, int], int]:
    def inner(self: S, value: int) -> int:
        return function(self, value) + value

    return inner


class A:
    base = 4

    @lie
    def add(self, value: int, extra: int = 2) -> int:
        return value + extra + self.base

    @lie
    def again(self, value: int, *rest: int, **options: int) -> int:
        return value + len(rest) + len(options)

    @lie
    def recurse(self, value: int) -> int:
        return 0 if value == 0 else self.recurse(value - 1)


class B(A):
    base = 5

    def add(self, value: int, extra: int = 20) -> int:
        return value + extra + self.base

    def again(self, value: int, *rest: int, **options: int) -> int:
        print(rest, options, value)
        return value


def go(a: A) -> None:
    print(a.add(1), a.add(True), a.again(True), a.recurse(4))


go(A())
go(B())
