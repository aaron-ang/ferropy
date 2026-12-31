import asyncio


async def child(n: int) -> int:
    await asyncio.sleep(0)
    return n


def spawn(n: int) -> int:
    t = asyncio.create_task(child(n))
    return 1 if not t.done() else 0


def outer(n: int) -> int:
    return asyncio.run(child(n))


async def main() -> None:
    print(spawn(1))
    c = child(2)
    try:
        print(asyncio.run(c))
    except RuntimeError as e:
        print(e)
    c.close()


asyncio.run(main())
print(outer(4))
