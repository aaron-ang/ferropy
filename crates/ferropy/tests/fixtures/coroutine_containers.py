from __future__ import annotations

from collections.abc import Awaitable, Callable, Coroutine, Generator, Iterable, Iterator
from typing import Any


class Suspend:
    def __await__(self) -> Generator[None, None, None]:
        yield


def numbers(name: str) -> Iterator[int]:
    try:
        yield 1
        yield 2
    finally:
        print("numbers closed", name)


async def reader(name: str) -> int:
    items = numbers(name)
    first = next(items)
    await Suspend()
    return first


async def total(values: Iterable[int], function: Callable[[int], int]) -> int:
    result = 0
    for value in values:
        result += function(value)
        await Suspend()
    return result


async def rename(items: list[int], suffix: str = "s", *rest: int, flag: bool = False, **more: int) -> str:
    items.append(len(items))
    return f"{items} {suffix} {rest} {flag} {more}"


class Node:
    def __init__(self, name: str) -> None:
        self.name = name
        self.waiting: list[Coroutine[Any, Any, int]] = []
        self.current: Coroutine[Any, Any, int] | None = None

    async def visit(self) -> int:
        current = self.current
        if current is not None:
            return await current
        return -1

    @classmethod
    async def make(cls, name: str) -> Node:
        return cls(name)

    @staticmethod
    async def helper(n: int) -> int:
        return n * n


pending: list[Coroutine[Any, Any, int]] = []
current: Coroutine[Any, Any, int] = Node.helper(12)


def schedule(coroutine: Coroutine[Any, Any, int]) -> int:
    pending.append(coroutine)
    return len(pending)


def run_all() -> None:
    order = 0
    while pending:
        coroutine = pending.pop(0)
        try:
            coroutine.send(None)
        except StopIteration as stop:
            result: int = stop.value
            print("result", order, result)
        else:
            pending.append(coroutine)
        order += 1


items = [1]
text = rename(items, "t", 4, 5, flag=True, z=3)
items.append(7)
schedule(reader("a"))
schedule(total([1, 2, 3], lambda n: n + 1))
schedule(total((n for n in range(2)), abs))
schedule(current)
run_all()


async def use() -> None:
    print(await text)
    node = await Node.make("n")
    print(node.name, await node.visit())
    node.current = Node.helper(3)
    print(await node.visit())
    helper = Node.helper
    make = Node.make
    other = await make("m")
    print(await helper(4), other.name)
    other.waiting.append(helper(5))
    for c in other.waiting:
        print(await c)
    chosen = helper(6) if len(items) > 1 else helper(7)
    print(await chosen)
    fallback = other.current or helper(8)
    print(await fallback)
    print(await (await wrap(3)))
    held: Awaitable[Coroutine[Any, Any, int]] = wrap(4)
    inside = await held
    print(await inside)
    print(sorted([await helper(n) for n in (3, 1, 2)]))
    a, b = helper(1), helper(2)
    a, b = b, a
    print(await a, await b)


async def wrap(n: int) -> Coroutine[Any, Any, int]:
    return Node.helper(n)


async def nested(depth: int) -> int:
    if depth == 0:
        await Suspend()
        return 0
    try:
        child = nested(depth - 1)
        return await child + 1
    finally:
        print("unwind", depth)


def drive(coroutine: Coroutine[Any, None, object]) -> object:
    while True:
        try:
            coroutine.send(None)
        except StopIteration as stop:
            return stop.args


print(drive(use()))
print(drive(nested(3)))
n = nested(2)
n.send(None)
n.close()
n = nested(2)
n.send(None)
try:
    n.throw(KeyError("k"))
except KeyError as error:
    print("key", error)
r = reader("dropped")
r.send(None)
r = reader("again")
print("replaced")
r.send(None)
r.close()
s = str(r)
print(s.startswith("<coroutine object reader"), repr(r) == s, f"{r}" == s)
print({r: 1}[r], len({r, r}))


class Holder:
    def __init__(self, c: Coroutine[Any, Any, int]) -> None:
        self.c = c


def scope() -> None:
    h = Holder(reader("held"))
    h.c.send(None)
    print("in scope")
    h = Holder(reader("held2"))
    print("rebound")
    h.c.send(None)


scope()
print("end")
