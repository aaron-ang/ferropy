from collections.abc import Callable, Iterator
from typing import TypeAlias


class Updated:
    def __iadd__(self, other: object) -> "Updated":
        print("iadd")
        return self


class Hidden(Updated):
    def __radd__(self, other: object) -> int:
        return 42

    def __call__(self) -> int:
        return 1


class Other:
    def __iadd__(self, other: object) -> "Other":
        print("other")
        return self


class Added:
    def __add__(self, other: object) -> "Added":
        print("add")
        return self

    def __lt__(self, other: object) -> bool:
        print("lt")
        return True


def added(left: Added, function: Callable[[], int]) -> None:
    left += function
    left = left + function
    print(left < function)


class Doubled(Added):
    def __radd__(self, other: object) -> Added:
        print("doubled")
        return self


Number: TypeAlias = int | str


# No object of the right type is a `Doubled`.
def numbers(left: Added, right: int | str, alias: Number) -> None:
    left += right
    left += alias


class Alone:
    def __add__(self, other: object) -> "Alone":
        print("alone")
        return self


def alone(left: Alone, right: object) -> None:
    left += right


class Right:
    def __radd__(self, other: object) -> int:
        return 7


# `Hidden` has a `__radd__` too, but it is not the right operand.
def reflected(left: Callable[[], int]) -> None:
    print(left + Right())


def updated(left: Updated, right: object, number: Updated | int) -> None:
    left += right
    left += number


def called(left: Updated, right: Callable[[], int]) -> None:
    left += right


def either(left: Updated | Other, right: object) -> None:
    left += right


class Deferring:
    def __add__(self, other: object) -> "Deferring":
        if isinstance(other, int):
            return self
        return NotImplemented


def deferring(left: Deferring, right: int | str | list[int]) -> None:
    try:
        left += right
        print("added")
    except TypeError:
        print("TypeError")


class Failure(KeyError):
    def __add__(self, other: object) -> int:
        return 1


# No `ValueError` is a `Failure`.
def failed(error: ValueError) -> None:
    print(error + Right())


class Count:
    def __index__(self) -> int:
        return 2

    def __imul__(self, other: object) -> "Count":
        print("imul")
        return self


def multiplied(left: Count, right: object) -> None:
    left *= right


class Integers:
    def __radd__(self, other: object) -> int:
        if isinstance(other, int):
            return 8
        return NotImplemented


# The right operand names the only class with a method.
def built_in(value: int | str, optional: int | None, alias: Number) -> None:
    value += Right()
    optional += Right()
    alias += Right()
    print(value, optional, alias)


def partly(value: int | str) -> None:
    try:
        value += Integers()
        print(value)
    except TypeError:
        print("TypeError")


# A `Count` has no method for `+`, so either value runs the same one.
def mixed(value: Count | int) -> None:
    value += Right()
    print(value)


class Sequence:
    def __radd__(self, other: object) -> int:
        return 7

    def __rmul__(self, other: object) -> int:
        return 6

    def __iter__(self) -> Iterator[int]:
        return iter([1, 2])

    def __index__(self) -> int:
        return 2


class Longer(Sequence):
    def __radd__(self, other: object) -> int:
        return 8


# Python calls the reflected method before a list extends or a value repeats.
def reflects(value: int | list[int], right: Sequence) -> None:
    value += right
    print(value)


def repeats(value: int | str | list[int] | tuple[int, ...] | bytes) -> None:
    value *= Sequence()
    print(value)


added(Added(), Hidden())
reflects(1, Sequence())
reflects([1], Sequence())
reflects([1], Longer())
repeats(1)
repeats("a")
repeats([1])
repeats((1,))
repeats(b"a")
built_in(1, None, "a")
built_in("a", 2, 3)
partly(1)
partly("a")
mixed(Count())
mixed(1)
failed(ValueError())
multiplied(Count(), [1])
numbers(Added(), 1, "b")
numbers(Doubled(), "a", 2)
reflected(Hidden())
reflected(lambda: 1)
deferring(Deferring(), 1)
deferring(Deferring(), "a")
deferring(Deferring(), [1])
alone(Alone(), Hidden())
alone(Alone(), 1)
updated(Updated(), Hidden(), Hidden())
updated(Hidden(), 1, 2)
called(Updated(), Hidden())
either(Other(), Hidden())
either(Updated(), None)
