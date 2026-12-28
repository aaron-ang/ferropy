from collections.abc import Callable
from typing import TypeVar

C = TypeVar("C")
F = TypeVar("F")


def same(function: F) -> F:
    print("same")
    return function


def double(function: Callable[[C, int], int]) -> Callable[[C, int], int]:
    print("double")

    def inner(counter: C, amount: int) -> int:
        print("before")
        result = function(counter, amount) * 2
        print("after")
        return result

    return inner


def times(
    count: int,
) -> "Callable[[Callable[[Counter, int], int]], Callable[[Counter, int], int]]":
    print("times", count)

    def wrap(
        function: "Callable[[Counter, int], int]",
    ) -> "Callable[[Counter, int], int]":
        def inner(counter: "Counter", amount: int) -> int:
            result = 0
            for _ in range(count):
                result = function(counter, amount)
            return result

        return inner

    return wrap


class Counter:
    total: int

    def __init__(self) -> None:
        self.total = 0

    def name(self) -> str:
        return "counter"

    @double
    def add(self, amount: int) -> int:
        self.total += amount
        return self.total

    @times(3)
    @double
    def many(self, amount: int) -> int:
        self.total += amount
        print(self.name())
        return self.total

    @same
    def text(self, end: str = "!") -> str:
        return self.name() + end


class Loud(Counter):
    def name(self) -> str:
        return "LOUD"

    @double
    def add(self, amount: int) -> int:
        print("loud add")
        return super().add(amount) + 1


class Plain(Counter):
    def add(self, amount: int) -> int:
        print("plain add", amount)
        return super().add(amount) - 1


def argument(value: int) -> int:
    print("argument", value)
    return value


def make(counter: Counter) -> Counter:
    print("make")
    return counter


print("start")
counter = Counter()
print(counter.add(5))
print(make(counter).many(argument(2)))
print(counter.text(), counter.text("?"))
for item in [Counter(), Loud(), Plain()]:
    print(item.add(argument(1)), item.total)
    print(item.many(1), item.total)
    print(item.text())
print(Counter.add(Loud(), 4))
print(Loud().add(True))
