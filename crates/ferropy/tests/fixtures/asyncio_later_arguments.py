import asyncio
from collections.abc import AsyncIterator, Iterator

total = 1


async def items() -> AsyncIterator[int]:
    yield 1
    yield 2


async def double(value: int) -> int:
    await asyncio.sleep(0)
    return value * 2


async def add(values: AsyncIterator[int], other: int) -> int:
    return sum([value async for value in values]) + other


async def shift(values: Iterator[int], other: int) -> AsyncIterator[int]:
    for value in values:
        yield value + other


def keep(values: AsyncIterator[int], other: int) -> AsyncIterator[int]:
    print("keep", other)
    return values


async def grow() -> int:
    global total
    await asyncio.sleep(0)
    total += 10
    return total


async def assignments() -> None:
    x = 1
    print(await anext((x async for _ in items()), (x := 2)))
    print(await add((x async for _ in items()), (x := 3)))
    print(await add(values=(x async for _ in items()), other=(x := 4)))
    awaiting = keep((await double(x) for _ in range(2)), (x := 5))
    print([value async for value in awaiting])
    shifted = shift((x for _ in range(2)), (x := 6))
    print([value async for value in shifted])
    async for value in keep((x async for _ in items()), (x := 7)):
        print(value)
        x = 8
    task = asyncio.create_task(add((x async for _ in items()), (x := 9)))
    x = 10
    print(await task)
    print(await asyncio.gather(*[double(x) for _ in range(2)], double(x := 11)))
    print(sum([x async for _ in items()], (x := 12)))


async def suspensions() -> None:
    x = 1

    async def change() -> int:
        nonlocal x
        await asyncio.sleep(0)
        x += 10
        return x

    print(sum((x for _ in range(2)), await change()))
    print(max((x for _ in range(0)), default=await change()))
    task = asyncio.create_task(change())
    print(sum((x for _ in range(2)), await task))
    print(x)
    print(sum((total for _ in range(2)), await grow()))


asyncio.run(assignments())
asyncio.run(suspensions())
