from collections.abc import Awaitable, Callable, Coroutine, Generator
from typing import Any, TypeVar

A = TypeVar("A", bound=Awaitable[int])


class Wait:
    def __await__(self) -> Generator[None, None, int]:
        yield
        return 7


def traced(function: Callable[..., Coroutine[Any, Any, int]]) -> Callable[..., Coroutine[Any, Any, int]]:
    print("tracing")
    return function


class Runner:
    async def run(self, n: int) -> int:
        return 0


class One:
    async def run(self, n: int) -> int:
        return n + 1


class Two:
    @traced
    async def deco(self, n: int) -> int:
        return n + 2

    async def run(self, n: int) -> int:
        return await self.deco(n)


async def one() -> int:
    return await Wait()


async def bounded(value: A) -> int:
    return await value


async def default(function: Callable[[], Coroutine[Any, Any, int]] = one, *args: Coroutine[Any, Any, int]) -> int:
    total = await function()
    for arg in args:
        total += await arg
    return total


async def swallow() -> int:
    count = 0
    while True:
        try:
            await Wait()
        except KeyError:
            count += 1
            if count == 2:
                return count


def call(function: Callable[[int], Awaitable[int]], n: int) -> Awaitable[int]:
    return function(n)


async def main() -> None:
    print(await bounded(Wait()), await bounded(one()))
    print(await default(), await default(one, one(), one()))
    two = Two()
    print(await two.deco(1), await two.run(2))
    held = two.deco
    print(await held(5))
    print(await call(One().run, 1), await call(two.run, 1), await call(lambda n: one(), 1))
    stored = one()
    lazily = lambda: stored
    print(await lazily())
    offset = 10

    async def inner(n: int) -> int:
        nonlocal offset
        offset += n
        await Wait()
        return offset

    first, second = inner(1), inner(2)
    print(await second, await first, offset)
    makers: list[Callable[[int], Awaitable[int]]] = [inner, One().run, two.deco]
    for maker in makers:
        print(await maker(3))
    union: list[int | Coroutine[Any, Any, int]] = [1, one()]
    for item in union:
        if isinstance(item, int):
            print("int", item)
        else:
            print("coroutine", await item)
    try:
        await (one() if offset else Wait())
    finally:
        print("ok")
    print(f"{await one():>4}|{await inner(1)}")
    assert await one() == 7
    a = one()
    b = a
    print(a is b, a == b, a != b)
    print(await b)


def drive(coroutine: Coroutine[Any, None, object]) -> object:
    while True:
        try:
            coroutine.send(None)
        except StopIteration as stop:
            return stop.args


print(drive(main()))
s = swallow()
s.send(None)
s.throw(KeyError("a"))
try:
    s.throw(KeyError("b"))
except StopIteration as stop:
    print(stop.args)

selfish: list[Coroutine[Any, Any, None]] = []


async def reenter() -> None:
    try:
        selfish[0].send(None)
    except ValueError:
        print("running")
    try:
        await selfish[0]
    except (RuntimeError, ValueError):
        print("await self")


selfish.append(reenter())
print(drive(selfish[0]))
