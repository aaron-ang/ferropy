from collections.abc import AsyncIterator, AsyncGenerator, Coroutine, Generator
from typing import Any


class P:
    def __init__(self, n: str) -> None:
        self.n = n

    def __await__(self) -> Generator[str, str | None, str | None]:
        return (yield self.n)


class D:
    def __init__(self, n: str) -> None:
        self.n = n

    def __del__(self) -> None:
        print("del", self.n)


async def g(n: int, d: D) -> AsyncGenerator[int, None]:
    try:
        for i in range(n):
            try:
                print("  got", await P("p"))
            except KeyError as e:
                print("  key", e)
            yield i
    except GeneratorExit:
        print("  exit")
        raise
    finally:
        print("  fin", d.n)


async def step(a: AsyncGenerator[int, None]) -> int:
    return await anext(a)


async def close(a: AsyncGenerator[int, None]) -> None:
    await a.aclose()


async def throw(a: AsyncGenerator[int, None], e: BaseException) -> int:
    return await a.athrow(e)


def show(c: Coroutine[str, str | None, Any], value: str | None = None) -> None:
    try:
        print("suspended", c.send(value))
    except StopIteration as e:
        print("returned", e.args)
    except BaseException as e:
        print("raised", type(e).__name__)


def running() -> None:
    a = g(3, D("running"))
    c1 = step(a)
    show(c1)
    show(step(a))
    show(close(a))
    show(throw(a, ValueError("x")))
    show(c1, "sent")
    c1 = step(a)
    show(c1)
    try:
        c1.throw(KeyError("k"))
    except StopIteration as e:
        print("k", e.args)
    show(close(a))
    show(step(a))


async def lets_go(a: AsyncGenerator[int, None]) -> int:
    async for i in a:
        if i == 1:
            return i
    return -1


def drops() -> None:
    a = g(3, D("drop"))
    c = lets_go(a)
    show(c)
    show(c)
    show(c)
    print("before")
    del a
    del c
    print("after")
    b = g(1, D("never"))
    del b
    print("end")


async def outer(n: int) -> AsyncIterator[str]:
    async for i in g(n, D("inner")):
        try:
            yield f"o{i}"
        finally:
            print("  outer fin", i)


async def nested() -> None:
    async for s in outer(3):
        print(s)
        if s == "o1":
            break
    print("broke")
    o = outer(2)
    print(await anext(o))
    del o
    print("dropped")
    x = [s async for s in outer(2)]
    print(x)


def full(c: Coroutine[str, str | None, None]) -> None:
    while True:
        try:
            c.send(None)
        except StopIteration:
            return


def lazily(d: D) -> AsyncIterator[int]:
    return (i * 2 async for i in g(2, d) if i)


async def use() -> None:
    async for i in lazily(D("lazy")):
        print("lazy", i)
    e = (await P("q") for _ in [1, 2])
    print([v async for v in e])


running()
drops()
full(nested())
full(use())


async def first(n: int) -> int:
    print("first", n)
    return n


async def ordered() -> AsyncIterator[int]:
    yield await first(1)
    x = [await first(2), await first(3)]
    yield sum(x)
    if x:
        return
    yield 0


async def o() -> None:
    print([i async for i in ordered()])
    try:
        async for i in ordered():
            raise StopAsyncIteration("mine")
    except StopAsyncIteration as e:
        print(e)
    maybe: AsyncIterator[int] | None = ordered()
    if maybe is not None:
        print(await anext(maybe))
        print(await anext(maybe, None), await anext(maybe, None), await anext(maybe, "z"))


full(o())


async def receives() -> AsyncGenerator[int, D | None]:
    yield 1
    print("resumed")
    yield 2


async def held() -> None:
    generator = receives()
    print(await anext(generator))
    print(await generator.asend(D("sent")))
    try:
        print(await receives().athrow(StopIteration(5)))
    except RuntimeError as error:
        print(type(error.__cause__))


full(held())
