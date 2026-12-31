import asyncio
from collections.abc import AsyncIterator, Coroutine, Generator, Iterator


def count(limit: int) -> Generator[int, int | None, str]:
    try:
        for n in range(limit):
            yield n
        return "end"
    finally:
        print("closed", limit)


async def items(limit: int) -> AsyncIterator[int]:
    for n in range(limit):
        yield n


async def generators(limit: int) -> AsyncIterator[Iterator[int]]:
    for n in range(limit):
        yield count(n)


async def make(limit: int) -> Generator[int, int | None, str]:
    await asyncio.sleep(0)
    return count(limit)


async def maybe(limit: int) -> Iterator[int] | None:
    await asyncio.sleep(0)
    return count(limit) if limit else None


async def total(numbers: Iterator[int] | None) -> int:
    await asyncio.sleep(0)
    return -1 if numbers is None else sum(numbers)


async def main() -> None:
    first, second = await asyncio.gather(make(2), make(3))
    print(list(first), next(second))
    second.close()
    made = await asyncio.gather(*[make(n) for n in range(3)])
    print([list(each) for each in made])
    print(await total(await maybe(0)), await total(await maybe(4)))
    task = asyncio.create_task(make(2))
    held = {"task": await task}
    print(sum(held["task"]))
    async for each in generators(3):
        print(list(each))
    kept = [each async for each in generators(3)]
    print([sum(each) for each in kept])
    late = [(n * m for m in range(3)) async for n in items(3)]
    print([list(each) for each in late])
    lazy = [(n * m async for m in items(3)) for n in range(3)]
    print([[value async for value in each] for each in lazy])
    waiting: list[Coroutine[object, object, Iterator[int] | None]] = [maybe(2), maybe(0)]
    print([None if got is None else list(got) for got in [await one for one in waiting]])
    mixed: list[Iterator[int] | AsyncIterator[int] | int] = [count(2), items(2), 5]
    print(len(mixed), mixed[0] == mixed[0], mixed[0] == mixed[1])


asyncio.run(main())
