import asyncio


async def step(name: str, delays: int) -> str:
    for i in range(delays):
        print(name, i)
        await asyncio.sleep(0)
    print(name, "done")
    return name


async def fail(name: str) -> int:
    await asyncio.sleep(0)
    raise ValueError(name)


async def forever(name: str) -> None:
    try:
        await asyncio.sleep(3600)
    except asyncio.CancelledError as e:
        print(name, "cancelled", e.args)
        raise
    finally:
        print(name, "finally")


async def main() -> int:
    first = asyncio.create_task(step("a", 3))
    second = asyncio.create_task(step("b", 2))
    print("created", first.done())
    print(await first, await second)
    print(first.result(), first.done(), first.cancelled(), first.exception())
    a, b = await asyncio.gather(step("c", 1), step("d", 2))
    print(a, b)
    tasks = [asyncio.create_task(step(str(i), i)) for i in range(4)]
    print(await asyncio.gather(*tasks))
    for r in await asyncio.gather(fail("x"), step("y", 1), return_exceptions=True):
        print(repr(r))
    try:
        await asyncio.gather(fail("one"), fail("two"))
    except ValueError as e:
        print("caught", e)
    t = asyncio.create_task(forever("t"))
    await asyncio.sleep(0)
    print(t.cancel("why"), t.done())
    try:
        await t
    except asyncio.CancelledError as e:
        print("main saw", e.args, t.cancelled())
    slow = asyncio.create_task(forever("slow"))
    await asyncio.sleep(0.01)
    print(await asyncio.sleep(0.01, "slept"))
    print(await asyncio.sleep(0, result=5))
    return 7


print(asyncio.run(main()))
