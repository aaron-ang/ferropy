from collections.abc import AsyncIterator, Callable, Coroutine
from typing import Any


def deco(f: Callable[[int], AsyncIterator[int]]) -> Callable[[int], AsyncIterator[int]]:
    print("deco")
    return f


@deco
async def h(n: int) -> AsyncIterator[int]:
    yield n


class C:
    k = 3

    @staticmethod
    async def s(n: int) -> AsyncIterator[int]:
        yield n + 1

    @classmethod
    async def c(cls, n: int) -> AsyncIterator[int]:
        yield n + cls.k

    @property
    def p(self) -> AsyncIterator[int]:
        return self.c(5)

    async def m(self, *args: int, x: int = 2, **kw: int) -> AsyncIterator[int]:
        for a in args:
            yield a + x
        for k, v in kw.items():
            yield v


class E(C):
    async def m(self, *args: int, x: int = 2, **kw: int) -> AsyncIterator[int]:
        yield -1
        async for i in super().m(*args, x=x, **kw):
            yield i


async def gens() -> AsyncIterator[AsyncIterator[int]]:
    yield h(1)
    yield C().p


async def main() -> None:
    async for x in gens():
        async for y in x:
            print(y)
    c: C = E()
    print([i async for i in c.m(1, 2, x=3, z=5)])
    async for i in c.c(1):
        print(i)
    f = c.m
    print([i async for i in f(1)])


def full(c: Coroutine[Any, Any, None]) -> None:
    while True:
        try:
            c.send(None)
        except StopIteration:
            return


full(main())
