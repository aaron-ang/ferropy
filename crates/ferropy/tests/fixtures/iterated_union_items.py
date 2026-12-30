from collections.abc import Iterable
from typing import Generic, TypeVar

T = TypeVar("T")


class Box(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def __getitem__(self, key: int) -> T:
        return self.item


def show(x: Box[Iterable[int]] | list[list[int]]) -> None:
    for n in x[0]:
        print(n)


show(Box([1, 2]))
show([[3]])
