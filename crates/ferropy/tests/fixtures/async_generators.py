from collections.abc import AsyncGenerator, AsyncIterator, Coroutine, Generator
from typing import Any


class P:
    def __init__(self, n: str) -> None:
        self.n = n

    def __await__(self) -> Generator[str, None, str]:
        yield self.n
        return self.n + "!"


async def ticker(n: int) -> AsyncIterator[int]:
    print("start", n)
    try:
        for i in range(n):
            print("  waited", await P(f"p{i}"))
            yield i
    finally:
        print("  fin", await P("f"))


async def echo(n: int) -> AsyncGenerator[int, str | None]:
    try:
        for i in range(n):
            x = yield i
            print("  got", x)
    except ValueError as e:
        print("  caught", e)
        yield 99
    finally:
        await P("fin")
        print("  finally")


async def ignores() -> AsyncGenerator[int, None]:
    try:
        yield 1
    except GeneratorExit:
        yield 2
    yield 3


async def stops(kind: int) -> AsyncGenerator[int, None]:
    yield 1
    if kind == 0:
        raise StopAsyncIteration("s")
    if kind == 1:
        raise StopIteration("s")
    if kind == 2:
        raise KeyError("s")
    return


def run(c: Coroutine[str, Any, None]) -> None:
    steps: list[str] = []
    while True:
        try:
            steps.append(c.send(None))
        except StopIteration as e:
            print("done", e.args, steps)
            return
        except Exception as e:
            print("raised", repr(e), steps)
            return


async def loops() -> None:
    async for i in ticker(3):
        print("item", i)
    print([i * 2 async for i in ticker(2)])
    t = ticker(5)
    async for i in t:
        if i == 1:
            break
    print("next", await anext(t))
    print("next", await t.__anext__())
    print("default", await anext(ticker(0), -1))
    try:
        await anext(ticker(0))
    except StopAsyncIteration as e:
        print("stop", e.args)


async def sends() -> None:
    g = echo(3)
    print(await g.asend(None))
    print(await g.asend("hi"))
    print(await anext(g))
    print(await g.athrow(ValueError("v")))
    try:
        await anext(g)
    except StopAsyncIteration as e:
        print("end", e.args)
    await g.aclose()
    await g.aclose()
    g = echo(3)
    try:
        await g.asend("x")
    except TypeError:
        print("unstarted")
    print(await anext(g))
    await g.aclose()
    await g.athrow(ValueError("nothing"))
    g = echo(3)
    try:
        await g.athrow(ValueError("early"))
    except ValueError as e:
        print("early", e)
    g = ignores()
    print(await anext(g))
    try:
        await g.aclose()
    except RuntimeError:
        print("ignored")
    print(await anext(g))
    for _ in range(2):
        try:
            await g.aclose()
        except StopAsyncIteration as e:
            print("closed", e.args)
    g = ignores()
    print(await anext(g))
    try:
        print(await g.athrow(GeneratorExit()))
    except GeneratorExit:
        print("exit")


async def errors() -> None:
    for kind in range(4):
        g = stops(kind)
        try:
            async for i in g:
                print("item", i)
        except (RuntimeError, KeyError) as e:
            print(type(e).__name__, repr(e.__cause__))
        print([i async for i in g])


run(loops())
run(sends())
run(errors())
g = echo(2)
print(g == g, g != echo(1), bool(g), len({g, g}))
