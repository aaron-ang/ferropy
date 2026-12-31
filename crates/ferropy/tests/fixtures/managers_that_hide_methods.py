from collections.abc import AsyncIterator


class Manager:
    def __radd__(self, other: object) -> "Manager":
        print("right")
        return self

    def __enter__(self) -> int:
        return 1

    def __exit__(self, a: object, b: object, c: object) -> None:
        pass


class Left:
    def __aiter__(self) -> "Left":
        return self

    async def __anext__(self) -> int:
        raise StopAsyncIteration

    def __add__(self, other: object) -> Manager:
        print("left")
        return Manager()


def iterator(left: AsyncIterator[int]) -> None:
    with left + Manager():
        pass


def union(left: Left | int) -> None:
    with left + Manager():
        pass


iterator(Left())
union(Left())
