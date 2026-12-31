import asyncio
from collections.abc import Generator


class Counted:
    def __init__(self) -> None:
        self.hashes = 0

    def __hash__(self) -> int:
        self.hashes += 1
        if self.hashes == 6:
            raise ValueError("sixth")
        return 1

    def __eq__(self, other: object) -> bool:
        return self is other

    def __await__(self) -> Generator[None, None, int]:
        yield
        return self.hashes


async def value(n: int) -> int:
    return n


async def marks(log: list[str]) -> None:
    log.append("marker")


async def cancels_itself(tasks: list[asyncio.Task[int]]) -> int:
    tasks[0].cancel("self")
    return 1


async def fails() -> int:
    raise ValueError("seen")


async def checks(log: list[str]) -> int:
    await asyncio.sleep(0)
    log.append("checked")
    return 1


async def main() -> None:
    # Until 3.12, `gather` takes a turn for futures that are done.
    log: list[str] = []
    done = asyncio.create_task(value(1))
    await done
    marker = asyncio.create_task(marks(log))
    a, b = await asyncio.gather(done, done)
    log.append("after")
    await marker
    print(a, b, log)

    # A task that returns before it can be cancelled keeps the message.
    tasks: list[asyncio.Task[int]] = []
    tasks.append(asyncio.create_task(cancels_itself(tasks)))
    for _ in range(2):
        try:
            await tasks[0]
        except asyncio.CancelledError as e:
            print(e.args, tasks[0].cancelled())
    print(await asyncio.gather(*tasks, return_exceptions=True))

    counted = Counted()
    c, d = await asyncio.gather(counted, counted)
    print(c, d)
    try:
        c, d = await asyncio.gather(counted, counted)
    except ValueError as e:
        print(e)

    failed = asyncio.create_task(fails())
    await asyncio.sleep(0)
    print(failed.cancel(), failed.cancelled())


asyncio.run(main())


async def mixes_done_and_new() -> None:
    log: list[str] = []
    failed = asyncio.create_task(fails())
    await asyncio.sleep(0)
    try:
        a, b = await asyncio.gather(failed, checks(log))
        print(a, b)
    except ValueError as e:
        print(e, log)
    await asyncio.sleep(-(10**400))


asyncio.run(mixes_done_and_new())


async def returns_task() -> asyncio.Task[int]:
    task = asyncio.create_task(value(7))
    await task
    return task


async def gathers_old(old: asyncio.Task[int]) -> None:
    print(await old)
    # Releases differ in which futures of an earlier loop they take.
    try:
        a, b = await asyncio.gather(old, old)
        print(a, b)
    except (RuntimeError, ValueError) as e:
        print(type(e))
    try:
        a, b = await asyncio.gather(old, value(8))
        print(a, b)
    except (RuntimeError, ValueError) as e:
        print(type(e))
    try:
        a, b = await asyncio.gather(value(8), old)
        print(a, b)
    except (RuntimeError, ValueError) as e:
        print(type(e))


asyncio.run(gathers_old(asyncio.run(returns_task())))
