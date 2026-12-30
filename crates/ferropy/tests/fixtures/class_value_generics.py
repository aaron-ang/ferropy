from collections.abc import Callable, Iterator
from typing import Generic, TypeVar

T = TypeVar("T")


class Box(Generic[T]):
    size = 1

    def __init__(self, item: T) -> None:
        self.item = item


class Loud(Box[T]):
    size = 2

    def __init__(self, item: T) -> None:
        print("loud")
        super().__init__(item)


def note(text: str, n: int) -> int:
    print(text)
    return n


def pick(k: type[Box[int]]) -> type[Box[int]]:
    print("pick")
    return k


print(pick(Box)(note("arg", 1)).item, pick(Loud)(note("arg", 2)).item, pick(Loud).size)


class Meta:
    made: list["Meta"] = []

    def __init__(self) -> None:
        Meta.made.append(self)

    def __eq__(self, other: object) -> bool:
        return isinstance(other, type(self))

    def __iter__(self) -> Iterator[type["Meta"]]:
        yield type(self)
        yield Meta


class Sub(Meta):
    pass


print(Meta() == Sub(), Sub() == Meta(), len(Meta.made))
for k in Sub():
    print(k, k() == Meta())
a, b = Sub()
print(a is Sub, b is Meta)


def swap(k: type[Meta]) -> None:
    k = Sub if k is Meta else Meta
    print(k)
    print(type(k()))


swap(Meta)
swap(Sub)


def call(by: dict[str, Callable[..., object]]) -> None:
    print(type(by["m"]()), type(by["b"](3)))


call({"m": Meta, "b": Box, "n": note})
kinds: set[type] = {int, str}
kinds.add(Meta)
kinds.discard(int)
print(len(kinds), str in kinds, [k for k in (int, str, Meta) if k in kinds])
print(max([Meta, Sub], key=lambda k: k.__name__), min((int, str), key=repr))


def deflt(n: int, kind: type[int] = bool) -> int:
    return kind(n)


print(deflt(3), deflt(3, int), deflt(kind=int, n=4))
global_kind: type[Meta] = Meta


def rebind() -> None:
    global global_kind
    global_kind = Sub


rebind()
print(type(global_kind()), global_kind.__name__)
assert global_kind is Sub, "x"
print(f"{Meta!r:}")
boxes: list[type[Box[int]]] = [Box, Loud]
one: type[Box[int]] = Box
items: type[list[int]] = list
print([box(2).item for box in boxes], one(3).item, items((1, 2)))
