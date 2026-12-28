from types import TracebackType


class Base:
    def __init__(self) -> None:
        self.state = "idle"

    def __enter__(self) -> "Base":
        self.state = "busy"
        return self

    def __exit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        self.state = "idle"
        return False


class Child(Base):
    def __exit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        print("child sees", kind is None, error is None)
        return super().__exit__(kind, error, trace)


class Replacer:
    def __enter__(self) -> int:
        return 1

    def __exit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        raise LookupError("replaced")


class Broken:
    def __enter__(self) -> None:
        raise OSError("enter failed")

    def __exit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        print("never")
        return False


class Mutating:
    def __init__(self) -> None:
        self.value = 1

    def __enter__(self) -> "Mutating":
        return self

    def __exit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        self.value = 99
        return False


def child_block() -> str:
    with Child() as _:
        pass
    return "child"


def replaced() -> str:
    with Replacer():
        raise ValueError("first")
    return "unreachable"


def enter_failure() -> str:
    with Broken():
        return "never"
    return "unreachable"


def mutating() -> int:
    m = Mutating()
    with m:
        return m.value
    return -1


def finally_inside() -> str:
    try:
        with Base():
            raise KeyError("boom")
    except KeyError:
        return "caught"
    finally:
        print("finally runs")
    return "unreachable"


def bound_after() -> str:
    flag = "before"
    with Base():
        raise ValueError
    return flag


print(child_block())
for fn in (replaced, enter_failure, mutating, finally_inside, bound_after):
    try:
        print(fn())
    except Exception as err:
        print("raised", err)
