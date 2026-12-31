import asyncio
from collections.abc import AsyncGenerator


async def items() -> AsyncGenerator[int, None]:
    try:
        yield 1
        yield 2
    finally:
        print("closed")


async def first(generator: AsyncGenerator[int, None]) -> int:
    return await anext(generator)


async def release(held: list[AsyncGenerator[int, None]]) -> None:
    print("release")
    held.clear()
    print("released")
    await asyncio.sleep(0)
    print("end")


def prime() -> list[AsyncGenerator[int, None]]:
    generator = items()
    step = first(generator)
    try:
        step.send(None)
    except StopIteration as stop:
        print(stop)
    return [generator]


async def prime_inside() -> None:
    held = [items()]
    print(await anext(held[0]))
    await release(held)


asyncio.run(release(prime()))
asyncio.run(prime_inside())
