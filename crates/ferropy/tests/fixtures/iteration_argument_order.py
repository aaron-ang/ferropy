from typing import Callable, Iterator


class Loud:
    def __init__(self, stop: int) -> None:
        self.stop = stop
        self.at = 0

    def __iter__(self) -> "Loud":
        print("iter")
        return self

    def __next__(self) -> int:
        print("next")
        if self.at == self.stop:
            raise StopIteration
        self.at += 1
        return self.at


class Gen:
    def __iter__(self) -> Iterator[int]:
        print("gen iter")
        return self.items()

    def items(self) -> Iterator[int]:
        print("gen start")
        yield 1
        yield 2


class Broken:
    def __iter__(self) -> Iterator[int]:
        raise ValueError("no iterator")


def note(text: str) -> int:
    print(text)
    return 9


def f(a: int, b: int, *, key: int) -> None:
    print("f", a, b, key)


def g(*xs: int, **ks: int) -> None:
    print("g", xs, ks)


f(*Loud(2), key=note("key"))
g(*Loud(2), key=note("key"))
g(*Gen(), key=note("key"))
g(*Gen(), **{"k": 5})
g(note("first"), *Loud(1), key=note("key"))
g(*Loud(1), *Gen(), key=note("key"))
g(*Loud(1))
try:
    g(*Broken(), key=note("key"))
except ValueError as error:
    print(error)
def make(tag: str) -> Callable[..., None]:
    def inner(*xs: int, **ks: int) -> None:
        print(tag, xs, ks)

    return inner


stored = make("stored")
stored(*Loud(2), key=note("key"))
stored(*Gen(), key=note("key"))
stored(*Loud(1), *Gen(), key=note("key"))


class Box:
    def m(self, *xs: int, key: int) -> None:
        print("m", xs, key)


Box().m(*Loud(2), key=note("key"))
Box().m(*Gen(), key=note("key"))
