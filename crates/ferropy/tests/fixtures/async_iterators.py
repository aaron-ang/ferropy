from collections.abc import AsyncIterator, AsyncGenerator, Coroutine, Generator, Callable
from typing import Any



class P:
    def __await__(self) -> Generator[int, None, None]:
        yield 1


class Count:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0

    def __aiter__(self) -> "Count":
        return self

    async def __anext__(self) -> int:
        await P()
        if self.i == self.n:
            raise StopAsyncIteration
        self.i += 1
        return self.i


class Tree:
    def __init__(self, v: int, kids: "list[Tree]") -> None:
        self.v = v
        self.kids = kids

    async def __aiter__(self) -> AsyncIterator[int]:
        yield self.v
        for kid in self.kids:
            async for v in kid:
                yield v

    async def pairs(self) -> AsyncGenerator[tuple[int, str], None]:
        async for v in self:
            yield v, str(v)


async def total(items: AsyncIterator[int]) -> int:
    t = 0
    async for i in items:
        t += i
    return t


async def main() -> int:
    tree = Tree(1, [Tree(2, [Tree(3, [])]), Tree(4, [])])
    print([v async for v in tree])
    async for a, b in tree.pairs():
        print(a, b)
    print(await total(Count(3)), await total(aiter(tree)), 0)
    print(await anext(Count(1)), await anext(Count(0), None))
    gen = (v * 2 async for v in tree if v != 2)
    print(await total(gen))
    gen2 = (await total(Count(i)) for i in range(4))
    print([x async for x in gen2])
    held: list[AsyncIterator[int]] = [Count(2), gen, aiter(tree)]
    for h in held:
        print(await total(h))
    fs: dict[str, Callable[[int], AsyncIterator[int]]] = {"up": up, "down": down}
    for k, f in fs.items():
        print(k, [x async for x in f(3)])

    async def nested(n: int) -> AsyncIterator[int]:
        nonlocal_total = n + len(held)
        yield nonlocal_total
        yield tree.v
    print([x async for x in nested(1)])
    return 0


async def up(n: int) -> AsyncIterator[int]:
    for i in range(n):
        await P()
        yield i


async def down(n: int) -> AsyncIterator[int]:
    while n:
        n -= 1
        yield n


def run(c: Coroutine[Any, Any, int]) -> None:
    n = 0
    while True:
        try:
            c.send(None)
            n += 1
        except StopIteration as e:
            v: int = e.value
            print("done", v, n)
            return


run(main())
