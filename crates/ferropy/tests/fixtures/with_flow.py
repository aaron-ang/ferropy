from types import TracebackType


class Plain:
    def __enter__(self) -> int:
        return 7

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None) -> None:
        print("plain out", repr(error))


def branches(flag: bool) -> int:
    if flag:
        with Plain() as n:
            return n
    else:
        y = 2
    print("reached")
    return y


def swallowed(flag: bool) -> int:
    while True:
        with Plain() as n:
            if flag:
                return n
            break
    return 0


def raising(flag: bool) -> str:
    if flag:
        with Plain(), Plain():
            raise ValueError("x")
    return "fine"


def twice() -> int:
    with Plain() as a:
        b = a * 2
        with Plain() as c:
            d = b + c
        e = d + c
    return a + b + c + d + e


class Raiser:
    def __enter__(self) -> None:
        pass

    def __exit__(self, *args: object) -> None:
        raise ValueError("exit")


def raises_in_exit() -> int:
    x: int | str = "s"
    try:
        with Raiser():
            x = 5
        x = "t"
    except ValueError:
        if isinstance(x, int):
            return x
        return -1
    return 0


def raises_in_exit_of_empty_body() -> int:
    x: int | str = "s"
    try:
        x = 1
        with Raiser():
            pass
        x = "t"
    except ValueError:
        if isinstance(x, int):
            return x
        return -1
    return 0


class RaisingEnter:
    def __enter__(self) -> None:
        raise ValueError("enter")

    def __exit__(self, *args: object) -> None:
        pass


def raises_in_enter() -> int:
    x: int | str = "s"
    try:
        x = 1
        with RaisingEnter():
            x = "u"
        x = "t"
    except ValueError:
        return x + 1 if isinstance(x, int) else -1
    return 0


def raises_in_enter_at_the_end(e: RaisingEnter) -> int:
    x: int | str = "s"
    try:
        x = 1
        with e:
            x = "u"
    except ValueError:
        return x + 1 if isinstance(x, int) else -1
    return 0


print(branches(True), branches(False), swallowed(True), swallowed(False), raising(False), twice())
try:
    raising(True)
except ValueError as error:
    print(error)
print(raises_in_exit(), raises_in_exit_of_empty_body(), raises_in_enter(), raises_in_enter_at_the_end(RaisingEnter()))
