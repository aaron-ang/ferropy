from collections.abc import Callable


class Base:
    def __add__(self, other: object) -> "Base":
        return self

    def __lt__(self, other: object) -> bool:
        return True


class Derived(Base):
    def __radd__(self, other: object) -> Base:
        print("radd")
        return self

    def __gt__(self, other: object) -> bool:
        return False

    def __call__(self) -> int:
        return 1


def union(left: Base, right: Base | int) -> None:
    left += right
    print(type(left).__name__)


def anything(left: Base, right: object) -> None:
    left += right
    print(type(left).__name__)


def function(left: Base, right: Callable[[], int]) -> None:
    print(type(left + right).__name__)
    print(left < right)
    left += right
    print(type(left).__name__)


def one() -> int:
    return 1


def two() -> int:
    return 2


def accepted(left: Base, flag: bool) -> None:
    print(left < one)
    left += one
    left += one if flag else two


union(Base(), Derived())
anything(Base(), Derived())
function(Base(), Derived())
accepted(Base(), True)
