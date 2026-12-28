from types import TracebackType


class Manager:
    def __init__(self, name: str, suppress: bool) -> None:
        self.name = name
        self.suppress = suppress
        self.seen = 0

    def __enter__(self) -> "Manager":
        print("enter", self.name)
        return self

    def __exit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        self.seen += 1
        print("exit", self.name, kind is None, error is None, trace is not None)
        return self.suppress


def returns() -> int:
    with Manager("r", False):
        return 5


def raises() -> str:
    with Manager("s", True):
        raise ValueError("suppressed")
    return "after suppressed"


def raises_through() -> None:
    with Manager("t", False):
        raise KeyError("through")


def loops() -> int:
    total = 0
    for i in range(4):
        with Manager("l" + str(i), False):
            if i == 1:
                continue
            if i == 3:
                break
            total += i
    return total


def nested() -> str:
    with Manager("outer", False), Manager("inner", True):
        raise ValueError("inner suppresses")
    return "nested done"


def tuple_target() -> int:
    with Manager("tup", False) as manager:
        return manager.seen + 1
    return 0


class Holder:
    def __init__(self) -> None:
        self.inner = Manager("slot", False)


def attribute_target(holder: Holder) -> str:
    with Manager("attr", False) as holder.inner:
        return holder.inner.name
    return "unreachable"


print(returns())
print(raises())
print(loops())
print(nested())
print(tuple_target())
print(attribute_target(Holder()))
try:
    raises_through()
except KeyError as err:
    print("caught", err)
