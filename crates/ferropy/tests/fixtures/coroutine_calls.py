from collections.abc import Callable
from typing import TypeVar

T = TypeVar("T")


async def add(a: int, b: int = 2) -> int:
    return a + b


async def greet(name: str, *rest: str, **options: int) -> str:
    print("greet", name, rest, options)
    return "hi " + name


async def nothing() -> None:
    print("nothing")


async def fact(n: int) -> int:
    if n <= 1:
        return 1
    return n * await fact(n - 1)


async def even(n: int) -> bool:
    return True if n == 0 else await odd(n - 1)


async def odd(n: int) -> bool:
    return False if n == 0 else await even(n - 1)


async def stops() -> int:
    raise StopIteration(3)


async def identity(value: T) -> T:
    return value


async def apply(function: Callable[[int], int], value: int) -> int:
    return function(value)


async def append(items: list[int], item: int) -> list[int]:
    items.append(item)
    return items


async def optional(flag: bool) -> int | None:
    if flag:
        return 1
    return None


class Base:
    def __init__(self, name: str) -> None:
        self.name = name

    async def run(self, count: int) -> str:
        return f"{self.name} {count}"

    async def twice(self) -> str:
        return await self.run(1) + await self.run(2)

    @staticmethod
    async def fixed(x: int) -> int:
        return x * 2

    @classmethod
    async def make(cls, name: str) -> "Base":
        return cls(name)

    async def down(self, n: int) -> int:
        if n == 0:
            return 0
        return 1 + await self.down(n - 1)

    async def __call__(self, x: int) -> int:
        return x + len(self.name)


class Child(Base):
    async def run(self, count: int) -> str:
        return "child " + await super().run(count * 10)


async def main(limit: int) -> int:
    print(await add(1), await add(b=await add(3), a=4))
    text = await greet("x", "y", "z", k=1)
    print(text)
    names = ["p", "q"]
    print(await greet("a", *names, n=2))
    await nothing()
    print(await fact(10), await even(10), await odd(7))
    try:
        await stops()
    except RuntimeError as error:
        print("runtime", error, repr(error.__cause__))
    print(await identity("t"), (await identity(3)) + 1)
    print(await apply(lambda x: x * 3, 5))
    items = [1]
    print(await append(items, 2), items)
    value = await optional(True)
    if value is not None:
        print(value + 1)
    print(await optional(False))
    things: list[Base] = [Base("b"), Child("c")]
    for thing in things:
        print(await thing.run(1), await thing.twice(), await thing.down(3), await thing(4))
    print(await Base.fixed(4), (await Base.make("made")).name)
    print([await add(x) for x in range(3)], {x: await add(x) for x in range(2)}, {await add(1) for _ in range(2)})
    print([x for x in range(5) if await even(x)])

    async def inner(y: int) -> int:
        return y + limit

    print(await inner(2))
    print(sum([await inner(1), 2]), max(await add(1), await add(5)), f"{await add(1)!r:>4}")
    a, b = await add(1), await add(2)
    print(a, b, a < await add(3) < 9, await even(1) or await odd(1), not await even(2))
    print(2 in [await add(0)], await even(2) and "yes", (await add(1)) if await even(2) else 0)
    if (z := await add(7)) > 3:
        print(z)
    while await add(z) > 5:
        z -= 3
    print(z)
    items[await add(-2)] += await add(4)
    print(items)
    assert await even(2), await greet("bad")
    try:
        raise ValueError(await add(1))
    except ValueError as error:
        print(error.args)
    finally:
        await nothing()
    return z


try:
    main(3).send(None)
except StopIteration as stop:
    result: int = stop.value
    print("result", result)

for thing in [Base("one"), Child("two")]:
    try:
        thing.run(2).send(None)
    except StopIteration as stop:
        text: str = stop.value
        print(text)

try:
    stops().send(None)
except RuntimeError as error:
    print(error)

try:
    add(1).throw(ValueError("thrown"))
except ValueError as error:
    print(error)
try:
    add(1).throw(StopIteration(2))
except StopIteration as stop:
    print("stop", stop.args)
except RuntimeError as error:
    print("replaced", error, repr(error.__cause__))
add(1).close()
try:
    add(1).send(3)
except TypeError as error:
    print("type error")
