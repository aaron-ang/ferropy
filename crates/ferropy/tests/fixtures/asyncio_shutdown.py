import asyncio
from collections.abc import AsyncGenerator


async def ticks(n: int) -> AsyncGenerator[int]:
    try:
        for i in range(n):
            await asyncio.sleep(0)
            yield i
    finally:
        print("closing ticks")
        await asyncio.sleep(0)
        print("closed ticks")


async def take() -> int:
    x = 0
    async for x in ticks(5):
        if x == 2:
            break
    return x


class Lock:
    def __init__(self) -> None:
        self.held = False

    async def __aenter__(self) -> "Lock":
        while self.held:
            await asyncio.sleep(0)
        self.held = True
        return self

    async def __aexit__(self, a: object, b: object, c: object) -> None:
        await asyncio.sleep(0)
        self.held = False


lock = Lock()
order: list[str] = []


async def critical(name: str) -> None:
    async with lock:
        order.append(name + "+")
        await asyncio.sleep(0)
        order.append(name + "-")


async def left() -> None:
    try:
        await asyncio.sleep(100)
    finally:
        print("left behind cleaned")


async def bad() -> None:
    try:
        await asyncio.sleep(100)
    finally:
        raise RuntimeError("bad cleanup")


async def boom() -> None:
    raise KeyError("boom")


async def main() -> str:
    print(await take())
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    await asyncio.gather(critical("a"), critical("b"), critical("c"))
    print(order)
    asyncio.create_task(left())
    asyncio.create_task(bad())
    asyncio.create_task(boom())
    await asyncio.sleep(0)
    return "end"


print(asyncio.run(main()))


async def raising() -> None:
    asyncio.create_task(left())
    await asyncio.sleep(0)
    raise ValueError("out")


try:
    asyncio.run(raising())
except ValueError as e:
    print("caught", e)


async def inside() -> None:
    c = boom()
    try:
        asyncio.run(c)
    except RuntimeError as e:
        print(e)
    finally:
        c.close()


asyncio.run(inside())
c = boom()
try:
    asyncio.create_task(c)
except RuntimeError as e:
    print(e)
c.close()


async def quits() -> None:
    await asyncio.sleep(0)
    raise SystemExit(3)


async def outer() -> None:
    t = asyncio.create_task(quits())
    try:
        await asyncio.sleep(10)
    except asyncio.CancelledError:
        print("outer cancelled")
        raise


try:
    asyncio.run(outer())
except SystemExit as e:
    print("exit", e.code)
