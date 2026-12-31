from collections.abc import Generator, Iterator


class Steps:
    def __iter__(self) -> "Steps":
        return self

    def __next__(self) -> int:
        raise StopIteration

    def __add__(self, other: object) -> int:
        return 1

    def __lt__(self, other: object) -> bool:
        return True


class Sending:
    def __iter__(self) -> "Sending":
        return self

    def __next__(self) -> int:
        raise StopIteration

    def send(self, value: None, /) -> int:
        return 1

    def throw(self, typ: object, val: object = None, tb: object = None, /) -> int:
        return 1

    def close(self) -> None:
        pass

    def __add__(self, other: object) -> int:
        return 1


class Right:
    def __radd__(self, other: object) -> int:
        return 7

    def __gt__(self, other: object) -> bool:
        return False


def iterator(items: Iterator[int]) -> None:
    print(items + Right())
    print(items < Right())


def union(items: Iterator[int] | int) -> None:
    items += Right()
    print(items)


def generator(items: Generator[int, None, None]) -> None:
    print(items + Right())


iterator(Steps())
union(Steps())
generator(Sending())
