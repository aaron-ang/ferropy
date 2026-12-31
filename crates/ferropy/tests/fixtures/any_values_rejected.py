from collections.abc import Callable, Iterable
from typing import Any, Generic, Literal, TypeVar

T = TypeVar("T")


class Node:
    shared: Any = 3

    def __init__(self) -> None:
        self.size = 0


class Box(Generic[T]):
    def __init__(self, value: T) -> None:
        self.value = value


def same(value: T) -> T:
    return value


def literal(value: Literal["a"]) -> None:
    pass


def pair(value: tuple[int, int]) -> None:
    pass


def call(value: Callable[[int], int]) -> None:
    pass


def iterate(value: Iterable[int]) -> None:
    pass


def variadic(*values: int, **named: int) -> None:
    pass


def make(value: type[Node]) -> None:
    pass


def operate(value: Any, flag: bool) -> None:
    print(value.size)
    print(value(1))
    print(value + 1)
    print(value[0])
    print(-value)
    print(value == 3)
    print(value is flag)
    print(1 in value)
    print(not value)
    print(value or 3)
    print(value if flag else 3)
    print(f"{value}")
    print([value])
    print((value, 1))
    print({"a": value})
    print(len(value), int(value))


def control(value: Any) -> None:
    if value:
        pass
    while value:
        break
    for item in value:
        pass
    assert value
    match value:
        case 1:
            pass
    with value:
        pass
    raise value


def store(value: Any, node: Node, items: dict[str, Any]) -> None:
    node.size = value
    items["a"] = value
    first, second = value
    first = second = value
    count = 0
    count += value


def pass_on(value: Any) -> None:
    same(value)
    Box(value)
    literal(value)
    pair(value)
    call(value)
    iterate(value)
    variadic(value)
    variadic(named=value)
    make(value)
    setattr(value, "size", 1)
