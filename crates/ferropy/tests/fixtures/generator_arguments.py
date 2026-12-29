from collections.abc import Callable, Iterator


# A generator keeps the arguments that its body does not read.
class Watched:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)

    def items(self) -> Iterator[int]:
        yield 1


def unread(
    watched: Watched, flag: bool, text: str, call: Callable[[int], int]
) -> Iterator[int]:
    yield 1
    print("resumed")


def packed(*rest: Watched) -> Iterator[int]:
    yield 1


def optional(watched: Watched | None = None) -> Iterator[int]:
    yield 1


class Box:
    def __init__(self, *numbers: int) -> None:
        self.numbers = numbers


def one() -> int:
    return 1


def temporaries(watched: Watched) -> Iterator[int]:
    print(Box(one()).numbers)
    yield 1


def double(n: int) -> int:
    return 2 * n


def run(items: Iterator[int]) -> None:
    print("made")
    for item in items:
        print("item", item)
    print("finished")


run(unread(Watched("unread"), True, "text", double))
run(packed(Watched("packed")))
run(optional(Watched("optional")))
run(Watched("method").items())
run(temporaries(Watched("temporaries")))

unfinished = unread(Watched("unfinished"), False, "", double)
print(next(unfinished))
del unfinished
print("deleted")
