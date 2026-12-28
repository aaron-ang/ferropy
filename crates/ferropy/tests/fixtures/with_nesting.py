from collections.abc import Iterator
from types import TracebackType


class Recorder:
    def __init__(self, name: str, suppress: bool) -> None:
        self.name = name
        self.suppress = suppress

    def __enter__(self) -> str:
        print("enter", self.name)
        return self.name

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None) -> bool:
        print("exit", self.name, error is None)
        return self.suppress


class FailingEnter:
    def __enter__(self) -> None:
        raise ValueError("enter failed")

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None) -> None:
        print("never")


def both() -> str:
    with Recorder("one", True), Recorder("two", False):
        raise SystemExit(3)
    return "continued"


def enter_seen() -> str:
    with Recorder("sees", True), FailingEnter():
        return "never"
    return "after"


def in_finally() -> str:
    try:
        with Recorder("inside", False):
            print("body")
            return "returned"
    finally:
        print("finally runs")
    return "suppressed"


def in_try() -> str:
    try:
        with Recorder("try", False):
            raise KeyError("k")
    except KeyError:
        return "caught"
    finally:
        print("finally after caught")
    return "unreachable"


def items() -> Iterator[int]:
    with Recorder("gen", False):
        yield 1
        yield 2
    print("gen done")


def closed_early() -> int:
    total = 0
    for value in items():
        total += value
        break
    return total


def suppressing() -> Iterator[int]:
    with Recorder("supp", True):
        yield 1
        raise ValueError("in generator")
    yield 2


print(both())
print(enter_seen())
print(in_finally())
print(in_try())
print(closed_early())
for value in suppressing():
    print(value)
