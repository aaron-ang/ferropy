from collections.abc import Coroutine, Generator
from typing import Any


class Pause:
    def __init__(self, name: str) -> None:
        self.name = name

    def __await__(self) -> Generator[str, None, None]:
        yield self.name


class Count:
    def __init__(self, stop: int) -> None:
        self.at = 0
        self.stop = stop

    def __aiter__(self) -> "Count":
        print("aiter", self.stop)
        return self

    async def __anext__(self) -> int:
        if self.at == self.stop:
            raise StopAsyncIteration
        self.at += 1
        await Pause(f"step {self.at}")
        return self.at

    def __del__(self) -> None:
        print("del", self.stop)


class Pairs:
    def __init__(self, stop: int) -> None:
        self.count = Count(stop)

    def __aiter__(self) -> "PairIterator":
        return PairIterator(self.count)


class PairIterator:
    def __init__(self, count: Count) -> None:
        self.count = count

    async def __anext__(self) -> tuple[int, str]:
        value = [i async for i in Count(1)][0] + self.count.at
        self.count.at += 1
        if value > 3:
            raise StopAsyncIteration
        return value, str(value) * 2


class Bad:
    def __aiter__(self) -> "Bad":
        return self

    async def __anext__(self) -> int:
        raise ValueError("bad")


class Double(Count):
    async def __anext__(self) -> int:
        return 2 * await super().__anext__()


async def loops() -> int:
    total = 0
    async for i in Count(3):
        print("item", i)
        total += i
    else:
        print("else", total)
    async for i in Count(5):
        if i == 2:
            continue
        if i == 4:
            break
        print("body", i)
    else:
        print("never")
    async for a, b in Pairs(2):
        print(a, b)
    for n in range(3):
        async for i in Double(3):
            if i == 4:
                break
        else:
            print("no")
        print(n)
    return total


async def raising() -> None:
    try:
        async for i in Bad():
            print(i)
    except ValueError as e:
        print("caught", e)
    finally:
        print("finally")
    try:
        async for i in Count(1):
            raise StopAsyncIteration("body")
    except StopAsyncIteration as e:
        print("mine", e)
    try:
        async for i in Count(9):
            try:
                if i == 2:
                    break
                if i == 1:
                    continue
            finally:
                print("inner", i)
    finally:
        print("outer")


async def early(c: Count) -> int:
    async for i in c:
        if i == 2:
            return i
    return -1


async def comps() -> None:
    print([i async for i in Count(3)])
    print(sorted({i % 2 async for i in Count(3)}))
    print({i: j async for i in Count(2) async for j in Double(2) if j > 2})
    print([i + j for i in range(2) async for j in Count(2) if i != j])
    print([[j async for j in Count(i)] for i in [1, 2]])
    print([a + b async for _, a in Pairs(2) for b in "xy"])


class Endless:
    def __aiter__(self) -> "Endless":
        return self

    async def __anext__(self) -> int:
        return 1


def stop(i: int) -> int:
    raise StopIteration(i)


async def stopping(i: int) -> int:
    return stop(i)


def first() -> list[int]:
    raise StopIteration("first")


async def stops() -> None:
    try:
        print([stop(i) async for i in Endless()])
    except StopIteration as e:
        print("stop", e.args)
    except RuntimeError as e:
        print("runtime", repr(e.__cause__))
    try:
        print({i: [stop(j) async for j in Endless()] for i in [1]})
    except StopIteration as e:
        print("stop", e.args)
    except RuntimeError as e:
        print("runtime", type(e.__cause__).__name__)
    try:
        print([stop(i) for i in [1]])
    except (StopIteration, RuntimeError) as e:
        print(repr(e))
    try:
        print({await stopping(i) for i in [1]})
    except (StopIteration, RuntimeError) as e:
        print(type(e).__name__)
    try:
        print([await early(Count(i)) for i in first()])
    except (StopIteration, RuntimeError) as e:
        print(repr(e))


def run(c: Coroutine[str, None, Any]) -> None:
    steps: list[str] = []
    while True:
        try:
            steps.append(c.send(None))
        except StopIteration as e:
            print("done", e.args, steps)
            return


run(loops())
run(raising())
c = Count(5)
run(early(c))
run(early(c))
run(comps())
run(stops())
print("end")
