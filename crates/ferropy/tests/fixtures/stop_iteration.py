from collections.abc import Iterator


class Done(StopIteration):
    pass


def fail(kind: int) -> int:
    if kind == 0:
        raise StopIteration("zero")
    if kind == 1:
        raise Done("one")
    return kind


def items(kind: int) -> list[int]:
    fail(kind)
    return [1]


def lazy(kind: int) -> Iterator[int]:
    yield 1
    yield fail(kind)


def stored(kind: int) -> Iterator[int]:
    return (fail(kind) for _ in [1])


def pass_through(kind: int) -> None:
    try:
        print([fail(kind) for _ in [1]])
    except StopIteration as error:
        print("list", error)
    try:
        print({fail(kind) for _ in [1]})
    except StopIteration as error:
        print("set", error)
    try:
        print({1: fail(kind) for _ in [1]})
    except StopIteration as error:
        print("dict", error)
    try:
        for _ in [1]:
            fail(kind)
    except StopIteration as error:
        print("for", error)
    try:
        for value in (item for item in items(kind)):
            print(value)
    except StopIteration as error:
        print("outer", error)


def suspended(kind: int) -> None:
    try:
        for value in lazy(kind):
            print("body", value)
    except RuntimeError as error:
        print("body", error, error.__cause__)


def stored_items(kind: int) -> None:
    generator = stored(kind)
    try:
        for value in generator:
            print("stored", value)
    except RuntimeError as error:
        print("stored", error, error.__cause__)


def caught_by_class(kind: int) -> None:
    try:
        fail(kind)
    except Done as error:
        print("done", error)
    except StopIteration as error:
        print("stop", error)


def loop_bodies(kind: int) -> None:
    total = 10
    for value in (item + total for item in [1, 2, 3]):
        print("rebound", value)
        total += 1
    print("total", total)
    try:
        for value in (item for item in [1, 2]):
            if value == 2:
                raise StopIteration("body")
            print("inner", value)
    except StopIteration as error:
        print("body", error)
    value = 0
    for value in (item + kind for item in [1, 2]):
        print("broken", value)
        break
    else:
        print("else")
    print("kept", value)
    try:
        for value in (fail(kind) for _ in [1]):
            print("element", value)
    except RuntimeError as error:
        print("element", error, error.__cause__)


for kind in range(2):
    pass_through(kind)
    suspended(kind)
    stored_items(kind)
    caught_by_class(kind)
    loop_bodies(kind)


class Ended(StopIteration):
    pass


def value_of_either(stop: Done | Ended) -> int:
    value: int = stop.value
    return value


print(value_of_either(Done(1)), value_of_either(Ended(2)))
