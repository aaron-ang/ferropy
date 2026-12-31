from collections.abc import Callable


class Reflected:
    def __radd__(self, other: object) -> int:
        return 42

    def __call__(self) -> int:
        return 1


# Python does not try the reflected method of an operand of the same class.
def same(left: Callable[[], int]) -> None:
    try:
        print(left + Reflected())
    except TypeError:
        print("TypeError")


def one() -> int:
    return 1


same(Reflected())
same(one)
