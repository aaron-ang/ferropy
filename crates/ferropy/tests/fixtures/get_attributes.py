from collections.abc import Callable
from typing import Any


class Base:
    kind = "base"
    shared: int = 7

    def __init__(self, size: int, name: str) -> None:
        self.size = size
        self.name = name
        self.items: list[int] = [size]
        self.maybe: int | None = None
        self.action: Callable[[int], int] = abs
        self.maker = Base

    def double(self) -> int:
        return self.size * 2

    @property
    def area(self) -> float:
        print("area read")
        if self.size < 0:
            raise AttributeError("negative")
        if self.size == 0:
            raise ValueError("zero")
        return self.size * 1.5

    @staticmethod
    def fixed(value: int) -> int:
        return value + 1

    @classmethod
    def make(cls, size: int) -> "Base":
        return cls(size, "made")

    def __call__(self) -> int:
        return self.size


class Child(Base):
    kind = "child"

    def double(self) -> int:
        return self.size * 20


class Slots:
    __slots__ = ("first", "second")

    def __init__(self) -> None:
        self.first = 1


class Late:
    def __init__(self) -> None:
        self.late: int


def said(text: str) -> str:
    print("name", text)
    return text


def held(base: Base) -> Base:
    print("object")
    return base


def default() -> int:
    print("default")
    return 99


def show(target: Base | Slots, name: str) -> None:
    try:
        value = getattr(target, name)
    except (AttributeError, ValueError) as error:
        print(name, type(error).__name__)
        return
    print(name, callable(value), value is None, isinstance(value, (str, list)))
    if not callable(value):
        print(value, str(value), repr(value))


def call(target: Base, name: str) -> None:
    value = getattr(target, name)
    if callable(value):
        value()
        print("called")


names = ["size", "name", "items", "maybe", "action", "maker", "kind", "shared"]
names += ["double", "area", "fixed", "make", "nope"]
for target in [Base(3, "b"), Child(4, "c"), Base(-1, "n"), Base(0, "z")]:
    for name in names:
        show(target, name)
for name in ["first", "second", "third"]:
    show(Slots(), name)

base = Base(5, "bee")
for name in ["size", "nope"]:
    print(getattr(base, name, default()), getattr(base, name, None))
for name in ["area"]:
    print(getattr(Base(-1, "m"), name, "fallback"))
    try:
        print(getattr(Base(0, "q"), name, "fallback"))
    except ValueError as error:
        print("ValueError", error)
for name in ["late"]:
    print(getattr(Late(), name, "unset"))
found = getattr(held(base), said("size"), default())
print(found)
for name in ["double"]:
    call(base, name)
    call(Child(1, "c"), name)

setattr(base, "ex" + "tra", [1])
for name in ["extra", "size", "nope"]:
    extra: Any = getattr(base, name, None)
    print(isinstance(extra, list), extra)
