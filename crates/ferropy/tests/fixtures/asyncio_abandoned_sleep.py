import asyncio
from collections.abc import Coroutine


def abandon(pause: Coroutine[asyncio.Future[None], None, None]) -> asyncio.Future[None]:
    inner = pause.send(None)
    pause.close()
    return inner


def begin(pause: Coroutine[asyncio.Future[int], None, int]) -> asyncio.Future[int]:
    return pause.send(None)


async def main() -> None:
    inner = abandon(asyncio.sleep(0.001))
    await asyncio.sleep(0.02)
    print(inner.done(), inner.cancelled())
    pause = asyncio.sleep(0.001, 42)
    begun = begin(pause)
    await asyncio.sleep(0.02)
    print(begun.result())
    try:
        pause.send(None)
    except StopIteration as stop:
        print("stop", stop)


asyncio.run(main())
