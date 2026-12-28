import functools
from ferropy import export


@export
class Point:
    def __init__(self, x: int, y: int) -> None:
        self.__x = x
        self.__y = y
        self.__hidden__ = "dunder"

    def __repr__(self) -> str:
        return f"Point({self.__x}, {self.__y})"

    def __add_to(self, other: "Point") -> "Point":
        return Point(self.__x + other.__x, self.__y + other.__y)

    def plus(self, other: "Point") -> "Point":
        return self.__add_to(other)

    def offset(self, by: int) -> int:
        return self.__x + by

    def bump(self) -> None:
        self.__x += 1
        self.__y = self.__y * 2

    def key(self) -> tuple[int, str]:
        return (self.__x, self.__hidden__)


@export
class _Sized:
    def __init__(self, width: int) -> None:
        self.__width = width

    def width(self) -> int:
        return self.__width

    def wider(self, other: "_Sized") -> bool:
        return self.__width > other.__width


@export
class __Anonymous:
    def __init__(self) -> None:
        self.__value = 7

    def value(self) -> int:
        return self.__value


@export
class ___:
    def __init__(self) -> None:
        self.__value = 8

    def value(self) -> int:
        return self.__value


@export
class Cell:
    def __init__(self) -> None:
        self.__items: list[int] = []

    def push(self, item: int) -> None:
        self.__items.append(item)

    @functools.cached_property
    def __total(self) -> int:
        return sum(self.__items)

    def total(self) -> int:
        return self.__total


@export
class Child(Point):
    def __init__(self, x: int, y: int) -> None:
        super().__init__(x, y)
        self.__x = -1

    def child_x(self) -> int:
        return self.__x
