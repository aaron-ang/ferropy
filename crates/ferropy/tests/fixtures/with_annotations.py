from types import TracebackType as TB
from typing import Optional, Type


class Optionals:
    def __enter__(self) -> "Optionals":
        return self

    def __exit__(self, kind: Optional[Type[BaseException]], error: Optional[BaseException], trace: Optional[TB]) -> bool:
        print("optionals", kind is None, error is None)
        return False


class Quoted:
    def __enter__(self) -> "Quoted":
        return self

    def __exit__(self, kind: "type[Exception] | None", error: "BaseException | None", trace: "TB | None") -> None:
        print("quoted", kind is None)


class Objects:
    def __enter__(self) -> "Objects":
        return self

    def __exit__(self, kind: object, error: object, trace: object) -> None:
        print("objects", "done")


class Varargs:
    def __enter__(self) -> "Varargs":
        return self

    def __exit__(self, *args: object) -> None:
        print("varargs")


class Conditional:
    def __enter__(self) -> "Conditional":
        return self

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: TB | None) -> bool:
        if kind is not None:
            print("conditional", error is not None)
        return kind is not None and error is not None


class Inherited(Conditional):
    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: TB | None) -> bool:
        print("inherited", kind is None)
        return super().__exit__(kind, error, trace)


def run() -> None:
    with Optionals(), Quoted():
        pass
    with Objects():
        pass
    with Varargs():
        pass
    with Conditional():
        raise ValueError("handled")
    with Inherited():
        raise KeyError("handled by the base")
    print("after")


run()
