from __future__ import annotations

from collections.abc import Callable
from typing import TypeVar

A = TypeVar("A")
F = TypeVar("F")
R = TypeVar("R")
S = TypeVar("S")


def tag(function: Callable[[S, A], R]) -> Callable[[S, A], R]:
    def inner(self: S, argument: A) -> R:
        result = function(self, argument)
        kept.append(repr(argument))
        return result

    return inner


def same(function: F) -> F:
    return function


kept: list[str] = []


class Shape:
    def __init__(self, name: str) -> None:
        self.name = name
        self.other: Shape | None = None

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Shape) and self.name == other.name

    def __hash__(self) -> int:
        return hash(self.name)

    def __str__(self) -> str:
        return f"<{self.name}>"

    def __repr__(self) -> str:
        return f"Shape({self.name!r})"

    @tag
    def link(self, other: Shape) -> Shape:
        self.other = other
        return self

    @tag
    def measure(self, sizes: list[int]) -> dict[str, int]:
        sizes.append(len(sizes))
        return {self.name: len(sizes) + sizes[0]}

    @tag
    def raw(self, value: object) -> object:
        return value

    @same
    def apply(self, function: Callable[[int], int]) -> int:
        return function(3)

    @tag
    def bump(self, values: tuple[int, ...]) -> float | None:
        return None if not values else values[0] / 2

    def via(self) -> str:
        text = ""
        for shape in [self, self.other]:
            if shape is not None:
                text += str(shape.raw(shape))
        return text


class Square(Shape):
    @tag
    def raw(self, value: object) -> object:
        return [value, super().raw(value)]


class Circle(Shape):
    def raw(self, value: object) -> object:
        return (value,)


def offset(value: int) -> int:
    return value + 1


one = Shape("one")
two = Square("two")
three = Circle("three")
print(one.link(two), one.other, two.link(three).link(one))
sizes = [1, 2]
print(one.measure(sizes), sizes)
print(one.via(), two.via(), three.via())
print(one.raw(1), two.raw("a"), three.raw(None), one.raw(one) == one)
print(one.apply(offset), two.apply(lambda n: n * n))
print(one.bump(()), one.bump((3, 4)))
shapes: dict[Shape, Shape] = {one: two, two: three, three: one}
for shape in shapes:
    print(shapes[shape].raw(shape))
print(kept)
