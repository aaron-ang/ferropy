from typing import Generic, Optional, TypeVar

T = TypeVar("T")
U = TypeVar("U")


class Box(Generic[T]):
    def __init__(self, x: T) -> None:
        self.x = x


class IntBox(Box[int]):
    def inc(self) -> int:
        self.x += 1
        return self.x

    def reset(self) -> None:
        self.x = 5


class Same(Box[T]):
    def put(self, z: T) -> None:
        self.x = z


class Swapped(Same[U], Generic[T, U]):
    def both(self, t: T, u: U) -> T:
        self.x = u
        return t


class Last(Swapped[str, int]):
    def end(self) -> None:
        self.x = 9


b = IntBox(1)
print(b.inc())
b.reset()
print(b.x)
s = Same("a")
s.put("b")
print(s.x)
l = Last(3)
print(l.both("k", 4), l.x)
l.end()
print(l.x)


def f(b: Box[int], d: Optional[int]) -> bool:
    return b.x == d


def g(b: Box[bool], flag: bool) -> bool:
    return b.x == flag


def h(b: Box[T], d: T) -> bool:
    if b.x == d:
        return True
    return False


def k(b: Box[Optional[int]]) -> str:
    if b.x == None:
        return "none"
    return "some"


print(f(Box(1), 1), g(Box(True), False), h(Box("a"), "a"), k(Box(None)), k(Box(2)))
