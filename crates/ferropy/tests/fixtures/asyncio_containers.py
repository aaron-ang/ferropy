import asyncio


async def f() -> int:
    return 1


async def g(x: asyncio.Future[int], y: "asyncio.Task[int] | int") -> int:
    if isinstance(y, int):
        return y
    return await x + await y


class Pool:
    def __init__(self) -> None:
        self.tasks: set[asyncio.Task[int]] = set()
        self.last: asyncio.Task[int] | None = None

    def spawn(self, n: int) -> asyncio.Task[int]:
        t = asyncio.create_task(self.run(n))
        self.tasks.add(t)
        self.last = t
        return t

    async def run(self, n: int) -> int:
        await asyncio.sleep(0)
        return n * n

    async def join(self) -> list[int]:
        return sorted(await asyncio.gather(*self.tasks))


async def main() -> None:
    t = asyncio.create_task(f())
    print(await g(t, t), await g(t, 3))
    p = Pool()
    for i in range(5):
        p.spawn(i)
    print(await p.join(), p.last is not None)
    print(sum(await asyncio.gather(*[f() for _ in range(3)])))
    print([await x for x in [asyncio.create_task(f())]])
    s = asyncio.sleep(0, "stored")
    print(await s)


asyncio.run(main())
