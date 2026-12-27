import shared
from shared import frame

from . import package, second

print("first")


def add(a: int, b: int) -> int:
    return shared.double(a) + second.triple(b)


def divide(a: int, b: int) -> int:
    return a // b


def loose(x):
    return x


def calls_loose(n: int) -> int:
    return loose(n)


def through_entry(n: int) -> int:
    return second.total_of(n)


def entry():
    import app

    return app


def caller() -> str:
    return frame()


class Square:
    def __init__(self, side: int) -> None:
        self.side = side

    def area(self) -> int:
        return self.side * self.side
