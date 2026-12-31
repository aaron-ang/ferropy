from collections.abc import Awaitable, Coroutine, Iterator
from typing import TypeVar

T = TypeVar("T")


def ticks() -> Iterator[int]:
    try:
        yield 1
        yield 2
    finally:
        print("ticks")


async def make(n: int) -> Iterator[int]:
    return (x + n for x in ticks())


async def items(value: Awaitable[Iterator[int]]) -> int:
    result = 0
    for item in await value:
        result += item
    return result


async def hold(its: list[Iterator[int]]) -> Iterator[int] | None:
    its.append(await make(5))
    print(next(its[0]))
    return None if len(its) > 1 else its[0]


def run(work: Coroutine[None, None, T]) -> T:
    try:
        work.send(None)
    except StopIteration as stop:
        result: T = stop.value
        return result
    raise RuntimeError("suspended")


print(run(items(make(3))))
its: list[Iterator[int]] = []
held = run(hold(its))
print(held is its[0])
its.clear()
print("cleared")
held = run(hold([ticks()]))
print(held)
