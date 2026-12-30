import functools
from collections.abc import Iterator
from dataclasses import dataclass
from enum import Enum
from typing import NamedTuple, Protocol, runtime_checkable

__all__ = [
    "Animal",
    "Base",
    "Child",
    "Color",
    "Divider",
    "Dog",
    "Doubled",
    "Frozen",
    "Hybrid",
    "Pair",
    "Point",
    "Robot",
    "Shadow",
    "Sized",
    "Slotted",
    "Span",
    "Tagged",
    "Tripled",
    "Version",
    "hidden",
    "make_point",
    "snapshot",
]


registry: list[str] = []


def size_of() -> int:
    return 5


class Point:
    """A point in the plane."""

    scale = 2

    def __init__(self, x: int, y: int = 0) -> None:
        self.x = x
        self.y = y

    def norm(self) -> int:
        return (self.x * self.x + self.y * self.y) * self.scale

    length = norm

    def shifted(self, dx: int = 1, *, dy: int = 0) -> "Point":
        return Point(self.x + dx, self.y + dy)

    def __repr__(self) -> str:
        return f"Point({self.x}, {self.y})"

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Point) and (self.x, self.y) == (other.x, other.y)

    def __hash__(self) -> int:
        return hash((self.x, self.y))

    def __len__(self) -> int:
        return 2

    def __iter__(self) -> Iterator[int]:
        return iter([self.x, self.y])

    def __call__(self, factor: int = 1) -> int:
        return self.norm() * factor

    def __enter__(self) -> "Point":
        self.x += 1
        return self

    def __exit__(self, kind: object, value: object, trace: object) -> bool:
        self.x -= 1
        return False


@functools.total_ordering
class Version:
    def __init__(self, major: int) -> None:
        self.major = major

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Version) and self.major == other.major

    def __lt__(self, other: "Version") -> bool:
        return self.major < other.major


@dataclass
class Pair:
    left: int
    right: int

    def total(self) -> int:
        return self.left + self.right


@dataclass(frozen=True)
class Frozen:
    value: int

    def doubled(self) -> int:
        return self.value * 2


@dataclass(slots=True)
class Slotted:
    value: int

    def tripled(self) -> int:
        return self.value * 3


class Color(Enum):
    RED = 1
    GREEN = 2

    def label(self) -> str:
        return self.name.lower()


class Span(NamedTuple):
    start: int
    stop: int

    def length(self) -> int:
        return self.stop - self.start


@runtime_checkable
class Sized(Protocol):
    def size(self) -> int:
        return 0


class Shadow:
    size_of = 9
    second = Point

    def value(self) -> int:
        return size_of()


class Animal:
    def __init__(self, name: str) -> None:
        self.name = name

    def speak(self) -> str:
        return "..."

    def describe(self) -> str:
        return f"{self.name} says {self.speak()}"


class Dog(Animal):
    def speak(self) -> str:
        return "woof"

    def describe(self) -> str:
        return "dog: " + super().describe()


class Robot:
    def speak(self) -> str:
        return "beep"


class Hybrid(Dog, Robot):
    def speak(self) -> str:
        return "hybrid"


class Base:
    def __init_subclass__(cls, tag: str = "") -> None:
        super().__init_subclass__()
        registry.append(f"{cls.__name__}:{tag}")

    def __class_getitem__(cls, item: type) -> str:
        return f"{cls.__name__}[{item}]"

    def who(self) -> str:
        return "base"


class Tagged:
    @classmethod
    def __init_subclass__(cls, tag: str = "") -> None:
        super().__init_subclass__()
        registry.append(f"tagged:{cls.__name__}")

    @classmethod
    def __class_getitem__(cls, item: type) -> str:
        return f"{cls.__name__}<{item}>"


class Doubled:
    def __new__(cls, value: int) -> int:
        return value * 2


class Tripled:
    @staticmethod
    def __new__(cls: type, value: int) -> int:
        return value * 3


class Child(Base):
    def who(self) -> str:
        return "child:" + super().who()


class Divider:
    def divide(self, n: int) -> float:
        return 1 / n


def make_point() -> Point:
    return Point(0, 0)


class Secret:
    def value(self) -> int:
        return 7


def hidden() -> Secret:
    return Secret()


def snapshot() -> list[str]:
    return list(registry)
