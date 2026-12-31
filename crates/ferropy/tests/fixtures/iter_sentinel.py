from collections.abc import Callable, Iterator


class Token:
    def __init__(self, name: str) -> None:
        self.name = name

    def __eq__(self, other: object) -> bool:
        print("compare", self.name)
        if isinstance(other, Token):
            return self.name == other.name
        return NotImplemented

    def __del__(self) -> None:
        print("del", self.name)


class Source:
    def __init__(self, limit: int) -> None:
        self.limit = limit
        self.count = 0

    def read(self) -> int:
        self.count += 1
        if self.count > self.limit:
            raise StopIteration
        return self.count

    def __call__(self) -> int:
        return self.read() * 10

    def __del__(self) -> None:
        print("del source")


def counter() -> Callable[[], int]:
    count = 0

    def step() -> int:
        nonlocal count
        count += 1
        return count

    return step


def tokens() -> None:
    names = ["a", "b", "stop", "c"]

    def take() -> Token:
        return Token(names.pop(0))

    found = iter(take, Token("stop"))
    for token in found:
        print("got", token.name)
    print("ended", names)
    print(next(found, None), names)


def fail() -> int:
    raise ValueError("failed")


def named(text: str) -> str:
    print("eval", text)
    return text


def again() -> None:
    source = Source(9)
    readings = iter(source.read, 3)
    del source
    print(list(readings))
    print("after")
    print(list(readings))


def nested() -> None:
    left = [3, 2, 1]
    held: list[Iterator[int]] = []

    def step() -> int:
        value = left.pop()
        if value == 2:
            print("inner", list(held[0]))
        return value

    held.append(iter(step, 3))
    print(list(held[0]))


def forward() -> Iterator[int]:
    yield from iter(counter(), 3)


print(list(iter(counter(), 4)))
print(sum(iter(counter(), 4.0)), [n * 2 for n in iter(counter(), 3)])
xs = [5, 0, 3, 2, 1]
for value in iter(xs.pop, 0):
    print(value + 1)
print(xs)
print(list(iter(Source(3).read, None)))
print(list(iter(Source(2), "x")))
tokens()
again()
nested()
print(list(forward()))
total = iter(lambda: 1, 1)
print(next(total, "none"))
broken = iter(fail, 0)
for _ in range(2):
    try:
        next(broken)
    except ValueError as error:
        print(error)
letters = iter("ab".upper, named("AB"))
print(list(letters))
for first, value in zip("abc", iter(counter(), 3)):
    print(first, value)
