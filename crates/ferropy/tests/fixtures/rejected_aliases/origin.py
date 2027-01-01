import time
from collections.abc import Iterator, Sequence


def main(argv: Sequence[str] | None = None) -> int:
    print("main", argv)
    return 1


class Base:
    def __init__(self, items: Sequence[str] | None = None) -> None:
        self.items = 1

    def method(self, items: Sequence[str] | None = None) -> int:
        return self.items

    @property
    def size(self) -> int:
        return len(list(map(str, [time.time()])))


class Derived(Base):
    pass


async def later(items: Sequence[str] | None = None) -> int:
    return 1


def steps(items: Sequence[str] | None = None) -> Iterator[int]:
    yield 1
