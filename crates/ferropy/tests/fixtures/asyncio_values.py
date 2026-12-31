import asyncio
from collections.abc import Generator
from asyncio import CancelledError, Task, create_task, gather
from asyncio import sleep as pause


class Box:
    def __init__(self, n: int) -> None:
        self.n = n

    async def grow(self, by: int) -> int:
        old = self.n
        await pause(0)
        self.n = old + by
        return self.n


class Later:
    def __init__(self, n: int) -> None:
        self.n = n

    def __await__(self) -> Generator[None, None, int]:
        yield
        return self.n


async def shielded(log: list[str]) -> str:
    try:
        await pause(10)
    except CancelledError:
        log.append("ignored")
    await pause(0)
    return "survived"


async def nested(depth: int) -> int:
    if depth == 0:
        await pause(0)
        return 0
    return 1 + await create_task(nested(depth - 1))


async def tick(log: list[str], name: str, delay: float) -> None:
    await pause(delay)
    log.append(name)


async def exits() -> None:
    log: list[str] = []
    t = create_task(shielded(log))
    await pause(0)
    t.cancel()
    print(await t, log, t.cancelled())
    never = create_task(shielded(log))
    never.cancel()
    try:
        await never
    except CancelledError:
        print("never ran", log, never.cancelled())
    try:
        never.result()
    except CancelledError as e:
        print("result", repr(e))
    pending = create_task(shielded(log))
    try:
        pending.result()
    except asyncio.InvalidStateError as e:
        print(type(e).__name__, e)
    try:
        pending.exception()
    except asyncio.InvalidStateError as e:
        print(type(e).__name__, e)
    pending.cancel(msg="m")
    for out in await gather(pending, create_task(nested(1)), return_exceptions=True):
        print(repr(out))


async def main() -> None:
    box = Box(1)
    a, b = await gather(box.grow(1), box.grow(10))
    print(a, b, box.n)
    print(await nested(5))
    log: list[str] = []
    tasks: list[Task[None]] = [
        create_task(tick(log, "slow", 0.03)),
        create_task(tick(log, "fast", 0.01)),
        create_task(tick(log, "zero", 0)),
        create_task(tick(log, "neg", -1)),
    ]
    for t in tasks:
        await t
    print(log)
    await exits()
    seen: dict[Task[int], str] = {}
    t1 = create_task(nested(0))
    seen[t1] = "one"
    print(t1 in seen, seen[t1], t1 == t1, isinstance(t1, int))
    await t1
    g = gather(*[nested(i) for i in range(1, 3)])
    print(g.done())
    print(await g, g.done(), g.result())
    inner = gather(*[tick(log, n, 1) for n in "xy"])
    await pause(0)
    print(inner.cancel())
    try:
        await inner
    except CancelledError as e:
        print("gather cancelled", e.args)
    maybe: Task[int] | None = None
    print(maybe)
    maybe = create_task(nested(1))
    if maybe is not None:
        print(await maybe)
    print(await gather(*[]))
    five, zero = await gather(Later(5), nested(0))
    print(await Later(4), five, zero)


asyncio.run(main())
print("again")
asyncio.run(main())
