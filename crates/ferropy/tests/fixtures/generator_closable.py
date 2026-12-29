from collections.abc import Iterator


# A class with `close` that these values never hold.
class Source:
    def __iter__(self) -> "Source":
        return self

    def __next__(self) -> int:
        raise StopIteration

    def close(self) -> None:
        print("never closed")


class Plain:
    def __init__(self) -> None:
        self.left = 2

    def __iter__(self) -> "Plain":
        return self

    def __next__(self) -> int:
        if not self.left:
            raise StopIteration
        self.left -= 1
        return self.left


class Bag:
    def __iter__(self) -> Iterator[int]:
        yield 1
        yield 2


def walk(n: int) -> Iterator[int]:
    if n:
        yield n
        yield from walk(n - 1)
    else:
        yield from Bag()
        yield from Plain()


class Node:
    def __init__(self, name: str, children: "list[Node]") -> None:
        self.name = name
        self.children = children

    def names(self) -> Iterator[str]:
        yield self.name
        for child in self.children:
            yield from child.names()


class Leaf(Node):
    def __init__(self, name: str) -> None:
        super().__init__(name, [])

    def names(self) -> Iterator[str]:
        yield "leaf " + self.name


def either(first: bool) -> Iterator[int]:
    yield from (Bag() if first else Plain())
    yield from iter([7, 8])
    yield from map(abs, [-9])


def backwards(counts: dict[int, int]) -> Iterator[int]:
    yield from reversed([1, 2])
    yield from reversed((3, 4))
    yield from reversed(range(3))
    yield from reversed(counts)
    yield from reversed(counts.values())


Source().close()
for name in Node("a", [Leaf("b"), Node("c", [])]).names():
    print(name)
for item in either(True):
    print(item)
for item in either(False):
    print(item)
for item in walk(2):
    print(item)
print(list(backwards({5: 6, 7: 8})))


class Restarts:
    def __iter__(self) -> Iterator[int]:
        return self

    def __next__(self) -> int:
        raise StopIteration


class Starts:
    def __iter__(self) -> Restarts:
        return Restarts()


def from_starts(source: Starts) -> Iterator[int]:
    yield from source


print(list(from_starts(Starts())))
