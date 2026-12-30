from collections.abc import Iterable, Iterator


class Bag:
    def __iter__(self) -> Iterator[int]:
        return iter([7])

    def __radd__(self, other: list[int]) -> list[int]:
        return [0]


class Text:
    def __iter__(self) -> Iterator[int]:
        return iter([7])

    def __radd__(self, other: list[int]) -> list[str]:
        return ["a"]


class Other:
    def __iter__(self) -> Iterator[int]:
        return iter([7])

    def __radd__(self, other: list[str]) -> list[int]:
        return [len(other)]


class Times:
    def __index__(self) -> int:
        return 2

    def __rmul__(self, other: list[int]) -> list[str]:
        return ["b"]


def iterable(k: list[int], more: Iterable[int]) -> None:
    k += more
    print(k)


def iterator(k: list[int], more: Iterator[int]) -> None:
    k += more
    print(k)


def union(k: list[int], more: list[int] | Bag) -> None:
    k += more
    print(k)


def text(k: list[int]) -> None:
    k += Text()
    print(k)


def other(k: list[int]) -> None:
    k += Other()
    print(k)


def times(k: list[int]) -> None:
    k *= Times()
    print(k)


iterable([1], Bag())
iterable([1], [2])
iterator([1], iter([5]))
union([1], Bag())
union([1], [4])
text([1])
other([1])
times([1])
