from collections.abc import Callable
from typing import Generic, TypeVar

T = TypeVar("T")


class Box(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def get(self) -> T:
        return self.item


class Err(Exception):
    def tag(self, k: int = 3) -> int:
        return k * 2


class Packer:
    def pack(self, *xs: int, sep: int = 0, **kw: int) -> int:
        return sum(xs) + sep + sum(kw.values())


def outer() -> int:
    return 7


class Holder:
    def m(self) -> int:
        return 5



def main() -> None:
    b = Box(4)
    g = b.get
    print(g(), Box("s").get(), outer())
    e = Err("x")
    t = e.tag
    print(t(), t(k=5), e.tag == t)
    p = Packer()
    pk = p.pack
    print(pk(1, 2, sep=10, z=4), pk(), Packer.pack(p, 5))
    h = Holder()
    lam = lambda: h.m
    print(lam()(), [h.m for _ in range(2)][1]())
    k = Holder.m
    print(k(h), getter_of(h)())


def getter_of(h: Holder) -> Callable[[], int]:
    return h.m


main()
