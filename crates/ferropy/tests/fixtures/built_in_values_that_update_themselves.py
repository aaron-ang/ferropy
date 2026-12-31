from collections.abc import Iterator


class Items:
    def __radd__(self, other: object) -> int:
        if isinstance(other, int):
            return 8
        return NotImplemented

    def __iter__(self) -> Iterator[int]:
        return iter([1, 2])


class Count:
    def __index__(self) -> int:
        return 2

    def __rmul__(self, other: object) -> int:
        if isinstance(other, int):
            return 5
        return NotImplemented


# ty does not check the parameter, as a list takes any iterable and a string any
# count.
class Measured:
    def __radd__(self, other: int | str) -> int:
        return other if isinstance(other, int) else len(other)

    def __rmul__(self, other: int | list[int]) -> int:
        return other if isinstance(other, int) else len(other)

    def __iter__(self) -> Iterator[int]:
        return iter([1, 2])

    def __index__(self) -> int:
        return 2


class Text:
    def __rmod__(self, other: object) -> str:
        return "rmod"


class Base:
    def __add__(self, other: object) -> int:
        return 1


class Right:
    def __radd__(self, other: object) -> int:
        return 7


def extended(value: int | list[int]) -> None:
    value += Items()
    print(value)


def repeated(value: int | list[int]) -> None:
    value *= Count()
    print(value)


def formatted(value: int | str) -> None:
    value %= Text()
    print(value)


def added(value: Base | int) -> None:
    value += Right()
    print(value)


def measured_list(value: int | list[int]) -> None:
    value += Measured()
    print(value)


def measured_text(value: int | str) -> None:
    value *= Measured()
    print(value)


extended([0])
repeated([4])
formatted("%s")
added(Base())
measured_list([1, 2])
measured_text("abc")
