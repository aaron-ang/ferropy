import asyncio
from collections.abc import Coroutine

tasks: list[asyncio.Task[None]] = []


async def wait(index: int) -> None:
    try:
        await tasks[index]
    except asyncio.CancelledError:
        print("cancelled", index)
        raise


async def collect(index: int, other: asyncio.Task[None]) -> None:
    try:
        await asyncio.gather(other, tasks[index])
    except asyncio.CancelledError:
        print("collected", index)
        raise


async def idle(name: str) -> None:
    try:
        await asyncio.sleep(100)
    except asyncio.CancelledError:
        print("woken", name)
        raise


async def mutual() -> None:
    tasks.clear()
    tasks.append(asyncio.create_task(wait(1)))
    tasks.append(asyncio.create_task(wait(0)))
    await asyncio.sleep(0)
    try:
        print(tasks[0].cancel())
    except RuntimeError as error:
        print(type(error).__name__)
    print([task.done() for task in tasks])


async def through_gather() -> None:
    tasks.clear()
    first = asyncio.create_task(idle("first"))
    tasks.append(asyncio.create_task(collect(1, first)))
    tasks.append(asyncio.create_task(wait(0)))
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    try:
        print(tasks[1].cancel("stop"))
    except RuntimeError as error:
        print(type(error).__name__)
    for _ in range(10):
        await asyncio.sleep(0)
    print(first.cancelled(), [task.cancelled() for task in tasks])


async def shared() -> None:
    tasks.clear()
    tasks.append(asyncio.create_task(idle("shared")))
    tasks.append(asyncio.create_task(wait(0)))
    tasks.append(asyncio.create_task(wait(0)))
    both = asyncio.create_task(collect(1, tasks[2]))
    await asyncio.sleep(0)
    await asyncio.sleep(0)
    print(both.cancel("all"))
    try:
        await both
    except asyncio.CancelledError as error:
        print("both", error)
    print([task.cancelled() for task in tasks])


async def last() -> None:
    await tasks[-1]


async def chain() -> None:
    tasks.clear()
    tasks.append(asyncio.create_task(idle("chain")))
    for index in range(50):
        tasks.append(asyncio.create_task(wait(index)))
    await asyncio.sleep(0)
    print(tasks[-1].cancel())
    try:
        await last()
    except asyncio.CancelledError:
        print(all(task.cancelled() for task in tasks))


def attempt(main: Coroutine[object, object, None]) -> None:
    try:
        asyncio.run(main)
    except RuntimeError as error:
        print("run", type(error).__name__)


attempt(mutual())
attempt(through_gather())
attempt(shared())
attempt(chain())
