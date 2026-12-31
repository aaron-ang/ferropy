import asyncio
from collections.abc import AsyncIterator, Iterator

numbers: list[int] = [2, 3]
maybe: list[int | None] = [None, 4]
floats: list[float] = [1.5]
flags: list[bool] = [True]


def widened() -> None:
    print([next(g) for g in [(x for _ in range(1)) for x in numbers for x in maybe]])
    print([next(g) for g in [(x for _ in range(1)) for x in flags for x in floats]])
    words: list[int | str] = ["a", 1]
    print([next(g) for g in [(x for _ in range(1)) for x in numbers for x in words]])
    print([next(g) for g in [(x for _ in range(1)) for x in ["s"] for x in words]])
    held: list[Iterator[int] | None] = [(y for y in [x]) for x in numbers for x in flags]
    print([list(g) for g in held if g is not None])


def unpacked() -> None:
    rows: list[list[int]] = [[1, 2, 3], [4, 5]]
    print([next(g) for g in [(a + sum(b) for _ in range(1)) for a, *b in rows]])
    print([next(g) for g in [(a + b for _ in range(1)) for [a, (b, *_)] in [(1, (2, 3)), (4, (5, 6))]]])
    nested = [[(x for _ in range(1)) for [x] in [(x,)]] for x in range(2)]
    print([next(row[0]) for row in nested])
    starred = [[(sum(x) for _ in range(1)) for _, *x in [(x, x, x)]] for x in range(3)]
    print([next(row[0]) for row in starred])


async def pairs() -> AsyncIterator[tuple[int, int, int]]:
    for n in range(3):
        yield n, n + 1, n + 2


async def main() -> None:
    late = [(a + sum(b) for _ in range(1)) async for a, *b in pairs()]
    print([next(g) for g in late])


widened()
unpacked()
asyncio.run(main())
