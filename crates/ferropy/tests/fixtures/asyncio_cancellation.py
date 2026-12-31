import asyncio
from asyncio import CancelledError


class Stop(CancelledError):
    pass


class Loud:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)


async def hold(name: str) -> int:
    loud = Loud(name)
    await asyncio.sleep(0)
    return len(loud.name)


async def stops() -> None:
    raise Stop("s")


async def inner() -> int:
    await asyncio.sleep(1)
    return 1


async def outer(t: asyncio.Task[int]) -> int:
    try:
        return await t
    except asyncio.CancelledError:
        print("outer", t.cancelled(), t.done())
        raise


async def recursion(n: int) -> int:
    if n == 0:
        return 0
    a, b = await asyncio.gather(recursion(n - 1), recursion(n - 1))
    return a + b + 1


async def producer(q: list[int]) -> None:
    for i in range(3):
        q.append(i)
        print("put", i)
        await asyncio.sleep(0.001)


async def consumer(q: list[int]) -> int:
    total = 0
    while total < 3:
        while not q:
            await asyncio.sleep(0)
        total += q.pop()
        print("total", total)
    return total


async def main() -> None:
    t = asyncio.create_task(stops())
    try:
        await t
    except Stop as e:
        print(repr(e), t.cancelled())
    print(await asyncio.gather(*[hold(n) for n in ["a", "bb"]]))
    i = asyncio.create_task(inner())
    o = asyncio.create_task(outer(i))
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    o.cancel("deep")
    try:
        await o
    except asyncio.CancelledError as e:
        print(e.args, i.cancelled(), o.cancelled())
    print(await recursion(6))
    q: list[int] = []
    _, n = await asyncio.gather(producer(q), consumer(q))
    print(n)
    t2 = asyncio.create_task(hold("late"))
    t2.cancel()
    print("before")
    try:
        await t2
    except asyncio.CancelledError:
        print("after")
    # Waiting for one failure leaves the others running.
    log: list[str] = []

    async def slow(name: str) -> None:
        await asyncio.sleep(0.005)
        log.append(name)

    async def quick() -> None:
        raise ValueError("quick")

    try:
        await asyncio.gather(slow("s"), quick())
    except ValueError as e:
        print(e, log)
    await asyncio.sleep(0.01)
    print(log)


asyncio.run(main())
print("end")
