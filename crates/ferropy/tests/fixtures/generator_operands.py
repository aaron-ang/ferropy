from collections.abc import Generator, Iterator


class Plain:
    def __init__(self, left: int) -> None:
        self.left = left

    def __iter__(self) -> "Plain":
        print("iter")
        return self

    def __next__(self) -> int:
        if not self.left:
            raise StopIteration
        self.left -= 1
        return self.left


def operands() -> Generator[str, str | None, str]:
    name = (yield "a") or "none"
    print("name", name)
    both = (yield "b") and (yield "c")
    print("both", both)
    last = (yield "d") or (yield "e") or "end"
    return last


def drive(answers: list[str | None]) -> None:
    g = operands()
    print(next(g))
    try:
        for answer in answers:
            print(g.send(answer))
    except StopIteration as stop:
        result: str = stop.value
        print("returned", result)


drive([None, "x", "y", None, None])
drive(["n", "", "z"])
drive(["n", None, None, "w"])


def finds() -> Generator[int, int, None]:
    while True:
        got = yield 0
        if got in [1, (yield 1)]:
            print("found")
        if (yield 2) in range((yield 3), (yield 4)):
            print("in range")
        a, *b = range((yield 5))
        print(a, b, min((yield 6), (yield 7)), max([(yield 8)], [3]))


f = finds()
next(f)
for n in [1, 5, 4, 1, 9, 3, 7, 2, 4, 0]:
    print(f.send(n))


def inner() -> Generator[int, None, str]:
    yield 1
    yield 2
    return "inner"


def either(items: list[int] | set[int] | Plain) -> Iterator[int]:
    yield from items


def sums() -> Generator[int, None, None]:
    first, second = inner()
    print(first, second, 2 in inner(), sorted(inner(), reverse=True))
    text = (yield from inner()) or "empty"
    print(text)
    yield from {3: 4}.values()
    yield from range(2)
    yield from (x * 2 for x in either(Plain(2)))


print(list(either([1])), list(either({2})), list(either(Plain(2))))
for item in sums():
    print(item)
