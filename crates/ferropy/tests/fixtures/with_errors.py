from types import TracebackType


class Quiet:
    def __enter__(self) -> "Quiet":
        return self

    def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None) -> bool:
        return False


def fail_inside() -> None:
    with Quiet():
        raise ValueError("inside")


fail_inside()
