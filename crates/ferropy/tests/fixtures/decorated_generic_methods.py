from collections.abc import Callable
from typing import Generic, TypeVar

S = TypeVar("S")
T = TypeVar("T")


def twice(function: Callable[[S], T]) -> Callable[[S], tuple[T, T]]:
    return lambda box: (function(box), function(box))


def bare(function: Callable[[T], None]) -> Callable[[T], None]:
    return function


class Box(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item
        self.reads = 0

    @twice
    def get(self) -> T:
        self.reads += 1
        return self.item

    @bare
    def reset(self) -> None:
        self.reads = 0

    def twice_reads(self) -> int:
        self.reset()
        self.get()
        return self.reads


class Named(Box[str]):
    label = "named"

    def tell(self) -> str:
        first, second = super().get()
        return self.label + first + second


box = Box(3)
print(box.get()[0] + 1, Box("a").get()[1] + "b", box.reads)
print(box.reset(), box.reads, box.twice_reads())
print(Named("x").tell(), Named("y").get(), Box.get(Named("z")))
