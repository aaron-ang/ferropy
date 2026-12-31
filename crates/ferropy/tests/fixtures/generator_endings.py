from collections.abc import Generator, Iterator

keep: list[Generator[int, int | None, str]] = []


class Asks:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        for ask in ("next", "send", "close", "throw", "default", "list"):
            try:
                if ask == "next":
                    next(keep[0])
                elif ask == "send":
                    keep[0].send(None)
                elif ask == "close":
                    keep[0].close()
                    print(self.name, "closed")
                elif ask == "throw":
                    keep[0].throw(KeyError("k"))
                elif ask == "default":
                    print(next(keep[0], -1))
                else:
                    print(list(keep[0]))
            except StopIteration as stop:
                kept: object = stop.value
                print(self.name, ask, "stops", kept is None)
            except (KeyError, ValueError) as error:
                print(self.name, ask, type(error).__name__)


def returns() -> Generator[int, int | None, str]:
    held = Asks("returns")
    yield 1
    print(held is not None)
    return "value"


def raises() -> Generator[int, int | None, str]:
    held = Asks("raises")
    yield 1
    if held.name:
        raise RuntimeError("boom")
    return ""


def finishes() -> Generator[int, int | None, str]:
    held = Asks("closes")
    try:
        yield 1
    finally:
        print(held.name, "finally")
    return ""


def itself() -> Generator[int, int | None, str]:
    try:
        next(keep[0])
    except ValueError:
        print("running")
    print(iter(keep[0]) is keep[0], bool(keep[0]))
    try:
        keep[0].close()
    except ValueError:
        print("still running")
    yield 1
    return ""


keep.append(returns())
print(next(keep[0]))
try:
    next(keep[0])
except StopIteration as stop:
    returned: str = stop.value
    print("returned", returned)
keep[0] = raises()
print(next(keep[0]))
try:
    next(keep[0])
except RuntimeError:
    pass
keep[0] = finishes()
print(next(keep[0]))
keep[0].close()
keep[0] = itself()
print(list(keep[0]))


def inner(name: str) -> Generator[int, int | None, str]:
    try:
        yield 1
    finally:
        print(name, "items", list(outer[0]))
    return ""


outer: list[Iterator[int]] = []


def holds() -> Iterator[int]:
    held = inner("function")
    yield next(held)


def expression() -> Iterator[int]:
    held = inner("expression")
    next(held)
    return (n for n in (1, 2) if held is not None)


outer.append(holds())
print(list(outer[0]))
outer[0] = expression()
print(list(outer[0]))
