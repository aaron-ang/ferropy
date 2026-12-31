import sys
from collections.abc import Awaitable, Callable, Coroutine, Generator
from typing import Any, NoReturn, TypeVar

T = TypeVar("T")


def log(function: Callable[[int], Awaitable[int]]) -> Callable[[int], Awaitable[int]]:
    async def wrapped(n: int) -> int:
        print("before", n)
        result = await function(n)
        print("after", result)
        return result

    return wrapped


@log
async def double(n: int) -> int:
    return n * 2


class Suspend:
    def __init__(self, name: str) -> None:
        self.name = name

    def __await__(self) -> Generator[str, None, str]:
        yield self.name
        return self.name.upper()


class Base:
    def run(self, n: int) -> Awaitable[int]:
        print("base")
        return double(n)

    async def go(self) -> str:
        return "base go"


class Sub(Base):
    async def run(self, n: int) -> int:
        print("sub")
        return n + 100

    async def go(self) -> str:
        return await Suspend("sub") + await super().go()


class Callee:
    async def __call__(self, n: int) -> int:
        return n - 1


async def guarded(name: str) -> str:
    try:
        return await Suspend(name)
    finally:
        print("finally", name)


async def fail() -> int:
    raise ValueError("no")


async def leave() -> NoReturn:
    raise KeyError("leave")


async def runs(base: Base) -> None:
    print(await base.run(1), await base.go())


async def identity(value: T) -> T:
    return value


async def forever(c: Coroutine[Any, Any, NoReturn]) -> None:
    await c


async def either(value: Coroutine[Any, Any, int] | int) -> int:
    if isinstance(value, int):
        return value
    return await value


async def main() -> None:
    print(await double(3))
    await runs(Base())
    await runs(Sub())
    held = Callee()
    pending = held(3)
    print(await pending, await held(9))
    call: Callable[[int], Awaitable[int]] = held
    print(await call(5))
    bad = fail()
    try:
        await bad
    except ValueError as error:
        print("caught", error)
    text = await identity("x")
    kept = identity(5)
    print(text, await kept)
    try:
        await forever(leave())
    except KeyError as error:
        print(error)
    print(await either(3), await either(Callee()(3)))
    first = guarded("a")
    second = guarded("b")
    print(await second, await first)
    table: dict[str, Callable[[str], Awaitable[str]]] = {"g": guarded}
    key = "g" if sys.argv else "h"
    print(await table[key]("t"))

    async def inner(n: int) -> str:
        return text * n

    made = [inner(i) for i in range(3)]
    for m in reversed(made):
        print(await m)
    lazily = lambda: made
    print(len(lazily()))
    recursive: Callable[[int], Awaitable[int]] = count
    print(await recursive(4))


async def count(n: int) -> int:
    if n == 0:
        return 0
    rest = count(n - 1)
    return 1 + await rest


def drive(coroutine: Coroutine[str, None, None]) -> None:
    while True:
        try:
            print("tick", coroutine.send(None))
        except StopIteration as stop:
            print("done", stop.args)
            return


drive(main())
g = guarded("dropped")
g.send(None)
del g
print("deleted")


def local() -> None:
    a = guarded("local")
    a.send(None)
    print("end of local")


local()


def hold() -> None:
    items = [guarded("item")]
    items[0].send(None)
    print("before clear")
    items.clear()
    print("after clear")
    other = [guarded("rebound")]
    other[0].send(None)
    other = []
    print("rebound", len(other))
    last = {"k": guarded("dict")}
    last["k"].send(None)
    del last
    print("dict gone")
    t = (guarded("tuple"), 1)
    t[0].send(None)
    print("use", len(t))
    print("still")


hold()
h = guarded("throw")
h.send(None)
try:
    h.throw(ValueError("in"))
except ValueError as error:
    print("thrown", error)
try:
    h.send(None)
except RuntimeError:
    print("finished")
i = guarded("close")
i.send(None)
i.close()
i.close()
j = guarded("early")
try:
    j.send("x")
except TypeError:
    print("type")
j.close()
try:
    guarded("s").throw(StopIteration(1))
except StopIteration:
    print("stop")
except RuntimeError:
    print("runtime")
