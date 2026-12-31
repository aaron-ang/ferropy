import asyncio

kept: list[asyncio.Task[None]] = []


async def idle() -> None:
    await asyncio.sleep(100)


async def wait(other: asyncio.Task[None]) -> None:
    await other


async def stubborn() -> None:
    try:
        await asyncio.sleep(100)
    except asyncio.CancelledError:
        kept.append(asyncio.create_task(idle()))
        kept.append(asyncio.create_task(wait(kept[0])))
        kept.append(asyncio.create_task(idle()))
        await asyncio.sleep(0)
        await asyncio.sleep(0)
        raise


async def main() -> None:
    asyncio.create_task(stubborn())
    await asyncio.sleep(0)


asyncio.run(main())
for index in [1, 1, 0, 2, 2]:
    try:
        print(index, kept[index].cancel())
    except RuntimeError as error:
        print(index, error)
    print([task.done() for task in kept])
