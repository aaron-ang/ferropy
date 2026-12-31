from collections.abc import AsyncGenerator, Generator


class D:
    def __del__(self) -> None:
        print("del")


class E(Exception):
    def __init__(self) -> None:
        print("constructed")
        super().__init__("e")


async def g() -> AsyncGenerator[int, None]:
    try:
        yield 1
    except ValueError:
        pass
    print("after")
    yield 2


def h() -> Generator[int, None, None]:
    try:
        yield 1
    except ValueError:
        pass
    print("after")
    yield 2


class Held(Exception):
    def __del__(self) -> None:
        print("del held")


async def k() -> AsyncGenerator[int, None]:
    for i in range(5):
        try:
            yield i
        except Held:
            print("handled")
        print("after")


async def more() -> None:
    a = k()
    await anext(a)
    print(await a.athrow(Held))
    print(await a.athrow(Held()))
    e = Held()
    print(await a.athrow(e))
    del e
    u = g()
    try:
        await u.athrow(E)
    except E:
        print("unstarted")


async def main() -> None:
    await more()
    a = g()
    print(await anext(a))
    print(await a.athrow(ValueError(D())))
    b = h()
    print(next(b))
    print(b.throw(ValueError(D())))
    c = g()
    await c.aclose()
    try:
        await c.athrow(E)
        print("none")
    except StopAsyncIteration:
        print("stop")
    except E:
        print("e")
    d = h()
    d.close()
    try:
        d.throw(E)
    except E:
        print("raised")


try:
    main().send(None)
except StopIteration:
    pass
