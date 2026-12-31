from collections.abc import AsyncIterator, AsyncGenerator, Awaitable
from typing import Any


async def g(n: int) -> AsyncGenerator[int, None]:
    yield n


async def gens() -> AsyncGenerator[AsyncIterator[int], None]:
    yield g(1)


async def syncs() -> None:
    async for x in gens():
        async for y in x:
            print(y)
    print(str(g(1))[:5], f"{g(1)!r}"[:3], f"{g(1)}"[:3], repr(g(1))[:4])
    d: dict[AsyncGenerator[int, None], int] = {}
    x2 = g(1)
    d[x2] = 1
    print(d[x2], x2 in d, x2 in [x2], x2 is x2, x2 is None, not x2)
    r = x2.__aiter__()
    print(r is x2, aiter(x2) is x2)
    print(await anext(r))
    y2: AsyncGenerator[int, None] | int = x2 if x2 else 3
    print(y2 == 3)


async def pairs() -> AsyncIterator[tuple[int, str]]:
    yield 1, "a"
    yield (2, "b")


async def dispatch(it: AsyncIterator[tuple[int, str]]) -> None:
    async for n, s in it:
        print(n + 1, s.upper())
    print({s: n async for n, s in pairs()}, sorted({n async for n, _ in pairs()}))


try:
    syncs().send(None)
except StopIteration:
    pass
try:
    dispatch(pairs()).send(None)
except StopIteration:
    pass
