import asyncio
from collections.abc import Callable, Iterator
from typing import Any


class Point:
    def __init__(self, x: int) -> None:
        self.x = x
        self.err: Exception = ValueError("held")
        self.half = 2.5
        self.big = 10**30
        self.label = "point"

    def __eq__(self, other: Any) -> bool:
        if isinstance(other, Point):
            return self.x == other.x
        return NotImplemented

    def __getitem__(self, key: Any) -> Any:
        if key is None:
            return self.get("x")
        return key

    def __contains__(self, key: Any) -> bool:
        return isinstance(key, int)

    def __call__(self, value: Any, *, other: Any = None) -> Any:
        if other is not None:
            return other
        return value

    def __del__(self) -> None:
        print("del", self.x)

    def get(self, name: str) -> Any:
        return getattr(self, name)

    def scale(self, by: float, *, offset: int = 0) -> float:
        return self.x * by + offset

    @classmethod
    def made(cls, x: int) -> "Point":
        return cls(x)

    @staticmethod
    def shout(text: str) -> str:
        return text.upper()


class Sized(Point):
    def scale(self, by: float, *, offset: int = 1) -> float:
        return super().scale(by, offset=offset) + 1


total: int = 0
last: Any = None


def store(point: Point, name: str) -> None:
    global total, last
    total = point.get(name)
    last = point.get(name)


def stored() -> int:
    held: int = last
    return held + total


def counter(point: Point, name: str) -> Callable[[], int]:
    value = point.get(name)
    count: int = 0

    def add() -> int:
        nonlocal count
        step: int = value
        count += step
        return count

    return add


def once(value: Any) -> Iterator[Any]:
    if value is not None:
        item: int = value
        yield item


async def later(point: Point, name: str) -> int:
    value = point.get(name)
    await asyncio.sleep(0)
    return value


def said(tag: str) -> Any:
    print("eval", tag)
    return len(tag)


def three(a: int, b: int, c: int = 4) -> int:
    return a * 100 + b * 10 + c


def optional(value: int | None = None) -> str:
    return "none" if value is None else str(value + 1)


def either(value: int | str) -> str:
    if isinstance(value, int):
        return f"int {value + 1}"
    return "str " + value


def narrowed(value: Any) -> float:
    if value is None:
        return -1
    if isinstance(value, bool):
        return 0
    if isinstance(value, (int, float)):
        return value + 1
    if isinstance(value, str):
        return len(value)
    if isinstance(value, Point):
        return value.x + value.scale(2)
    if isinstance(value, list):
        return len(value)
    return -2


def largest(point: Point, names: list[str]) -> int:
    best: int | None = None
    for name in names:
        value = point.get(name)
        if isinstance(value, int) and (best is None or value > best):
            best = value
        elif isinstance(value, (float, str)):
            print("skipped", value)
    return best or 0


def repeated(value: Any, depth: int) -> Any:
    if depth == 0:
        return value
    return repeated(value, depth - 1)


def attempt(point: Point, name: str) -> int:
    try:
        value: int = point.get(name)
    except AttributeError:
        return -1
    finally:
        print("finally")
    return value


def items(data: dict[str, Any], values: list[Any]) -> None:
    number: int = data["a"]
    numbers: list[int] = data["c"]
    print(number + 1, sum(numbers), numbers[0] + 1, Point.shout(data["b"]))
    found = data.get("a")
    print(found, found is None, optional(values[0]), narrowed(values.pop()))
    if (first := data["a"]) is not None:
        print(first)
    first = values[0]
    values[0] = 5
    print(first)


def failed(error: Exception) -> None:
    argument = error.args[0]
    print(argument)
    if isinstance(argument, str):
        print(argument.upper())


point = Point(5)
store(point, "x")
print(stored(), total, last)
add = counter(point, "x")
print(add(), add())
print(len(list(once(point.get("x")))), len(list(once(None))))
print(asyncio.run(later(point, "x")))
print(three(said("a"), said("bb")), three(b=said("a"), a=said("bbb"), c=1))
print(point == Point(5), point == 3, point == Point(6))
print(largest(point, ["x", "half", "big", "label"]))
print(point.scale(point.get("half"), offset=point.get("x")), point.scale(point.get("x")))
general: Point = Sized(2)
print(general.scale(point.get("half")), Point.made(point.get("x")).x)
print(optional(point.get("x")), either(point.get("x")), either(value=point.get("label")))
for value in [None, True, 3, 2.5, "four", [1, 2], Point(1), {1: 2}]:
    print(narrowed(value))
for name in ["x", "nope"]:
    print(attempt(point, name))
items({"a": 1, "b": "two", "c": [1, 2, 3]}, [1, "x", None, "abc"])
failed(ValueError("boom"))
failed(KeyError(3))
same: Point = repeated(point, 3)
print(same.x, same is point)
print(point(None), point(1), point(1, other=2), 3 in point)
real: float = point.get("x")
print(real, real / 2)
unnamed: int = point[None]
print(unnamed + 1)
anything: Any = 3
print(anything, repeated(anything, 1))
anything = "text"
print(anything)
try:
    raised: Exception = point.get("err")
    raise raised
except ValueError as error:
    print("caught", error)
del point, same
print("end")
