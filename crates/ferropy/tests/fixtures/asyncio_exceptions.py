import asyncio
from asyncio import CancelledError


class Node:
    def __init__(self) -> None:
        self.value: int | None = 1
        self.next: "Node | None" = None


state: int | None = 1
node = Node()


async def clear() -> None:
    global state
    state = None
    node.value = None


async def reads() -> None:
    global state
    print("global", state)
    await asyncio.sleep(0)
    print("global", state)
    state = 1
    node.value = 1
    t = asyncio.create_task(clear())
    await asyncio.sleep(0)
    print("attr", node.value, t.done())
    local: int | None = 1

    async def drop() -> None:
        nonlocal local
        local = None

    print("nonlocal", local)
    await asyncio.create_task(drop())
    print("nonlocal", local)


async def main() -> None:
    t = asyncio.create_task(clear())
    await reads()
    await t
    items = [1, 2, 3]

    async def shrink() -> None:
        items.pop()

    for i in items:
        asyncio.create_task(shrink())
        await asyncio.sleep(0)
        print(i, items)
    errors: list[type[BaseException]] = [CancelledError, asyncio.InvalidStateError, ValueError]
    for e in errors:
        print(e, e.__name__, issubclass(e, Exception), issubclass(e, BaseException))
    try:
        raise CancelledError("mine", 2)
    except (ValueError, CancelledError) as e:
        print(repr(e), str(e))
    try:
        raise asyncio.CancelledError
    except Exception:
        print("wrong")
    except BaseException as e:
        print(type(e), isinstance(e, asyncio.CancelledError), isinstance(e, Exception))
    err = asyncio.InvalidStateError("x")
    print(repr(err), isinstance(err, asyncio.InvalidStateError))

    async def raises_cancel() -> None:
        raise CancelledError("self")

    t2 = asyncio.create_task(raises_cancel())
    try:
        await t2
    except CancelledError as e:
        print(e.args, t2.cancelled())

    async def work() -> int:
        try:
            await asyncio.sleep(1)
        except CancelledError:
            return 5
        return 6

    t3 = asyncio.create_task(work())
    await asyncio.sleep(0)
    t3.cancel()
    t3.cancel()
    print(await t3, t3.cancel())

    async def chain() -> None:
        try:
            await asyncio.sleep(1)
        except CancelledError as e:
            raise ValueError("instead") from e

    t4 = asyncio.create_task(chain())
    await asyncio.sleep(0)
    t4.cancel()
    try:
        await t4
    except ValueError as e:
        print(repr(e), repr(e.__cause__), repr(t4.exception()))
    try:
        await asyncio.sleep(float("nan"))
    except ValueError as e:
        print(e)

    async def itself() -> None:
        await holder[0]

    holder: list[asyncio.Task[None]] = []
    holder.append(asyncio.create_task(itself()))
    try:
        await holder[0]
    except RuntimeError as e:
        print(type(e))


asyncio.run(main())
