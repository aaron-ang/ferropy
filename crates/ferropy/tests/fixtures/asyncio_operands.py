import asyncio


async def typed(e: asyncio.CancelledError | ValueError) -> str:
    return repr(e)


def key(t: asyncio.Task[int]) -> int:
    return t.result()


async def f(n: int) -> int:
    await asyncio.sleep(0)
    if n == 3:
        raise asyncio.InvalidStateError(n)
    return n


async def main() -> None:
    print(await typed(asyncio.CancelledError(1)), await typed(ValueError()))
    ts = [asyncio.create_task(f(n)) for n in (2, 1, 0)]
    for t in ts:
        await t
    print([key(t) for t in sorted(ts, key=key)])
    print(f"{ts[0].done()!r} {len({*ts, *ts})}")
    t = asyncio.create_task(f(3))
    try:
        await t
    except asyncio.InvalidStateError as e:
        print("ise", e.args)
    except Exception as e:
        print("other", e)
    match t.exception():
        case None:
            print("none")
        case _:
            print("else")
    try:
        try:
            raise asyncio.CancelledError()
        except* ValueError:
            print("no")
    except asyncio.CancelledError:
        print("star")
    c = asyncio.CancelledError
    print(c is asyncio.CancelledError, c("a").args)
    print(ts[0] is ts[0], ts[0] == ts[1])
    print({"a": t}["a"] is t, bool(t))
    g = (asyncio.create_task(f(n)) for n in range(2))
    for x in g:
        print(await x)
    asyncio.gather(*[f(1) for _ in range(2)])
    del t


asyncio.run(main())
