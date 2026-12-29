from collections.abc import Iterator


class Box:
    def __init__(self) -> None:
        self.xs = [2, 1]

    def __iter__(self) -> Iterator[int]:
        return iter(self.xs)

    def __del__(self) -> None:
        print("del")
        self.xs.clear()


class Steps:
    def __init__(self, n: int) -> None:
        self.n = n

    def __iter__(self) -> "Steps":
        return self

    def __next__(self) -> int:
        if self.n == 0:
            raise StopIteration
        self.n -= 1
        return self.n

    def __del__(self) -> None:
        print("del steps")


class Stairs:
    def __iter__(self) -> Steps:
        return Steps(2)

    def __del__(self) -> None:
        print("del stairs")


class Holder:
    def __init__(self, xs: list[int]) -> None:
        self.xs = xs

    def __iter__(self) -> Iterator[int]:
        return iter([1])

    def __del__(self) -> None:
        self.xs.clear()


class Counter:
    def __init__(self, xs: list[int]) -> None:
        self.xs = xs

    def __iter__(self) -> Iterator[int]:
        return iter([len(self.xs)])


def either(flag: bool) -> Box | Steps:
    return Box() if flag else Steps(2)


def zipped(xs: list[int]) -> list[tuple[int, int]]:
    return list(zip(Holder(xs), Counter(xs)))


def mapped(xs: list[int]) -> list[int]:
    return list(map(lambda a, b: a + b, Holder(xs), Counter(xs)))


def spread(xs: list[int]) -> list[tuple[int, int]]:
    return list(zip(*[Holder(xs)], Counter(xs)))


def make(flag: bool) -> Box | list[int]:
    return Box() if flag else [5]


print(sorted(Box()), sorted(Box(), key=str), sorted(make(True), key=str))
print(min(Box()), max(Box()))
print(min(make(True), key=str), max(make(True), key=str))
print(list(Box()), list(make(True)), tuple(Box()), tuple(make(True)))
print(sum(Box()), any(Box()), all(Box()), any(make(True)))
print(len(set(Box())), len(set(make(True))), 1 in Box())
print(dict.fromkeys(Box(), 0))
xs = [0]
xs.extend(Box())
xs.extend(make(True))
print(xs)
print([*Box()], [*make(True)])
for x in make(True):
    print(x)
print([x for x in Box()], list(enumerate(Box())))
print(sorted(either(True)), sorted(either(False)), min(either(True)))
print(list(Stairs()), sum(Stairs()), any(Stairs()), sorted(Stairs()))
print(zipped([1]), mapped([1]), spread([1]))
