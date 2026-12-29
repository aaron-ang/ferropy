from collections.abc import Generator


async def n(x: int) -> int:
    return x


def g() -> Generator[int, None, None]:
    try:
        yield 1
    except ValueError as error:
        print("got", error)
        yield 2


class Bag:
    def __init__(self) -> None:
        self.total = 0
        self.items = {"a": 1}

    def __enter__(self) -> "Bag":
        return self

    def __exit__(self, *args: object) -> None:
        print("exit", self.total)

    def __getitem__(self, key: int) -> int:
        return key

    def __setitem__(self, key: int, value: int) -> None:
        self.total = key + value

    def __contains__(self, key: int) -> bool:
        return key > 1


async def bag() -> Bag:
    return Bag()


async def pair() -> tuple[int, str]:
    return 1, "p"


async def names() -> list[str]:
    return ["b", "a"]


async def table() -> dict[str, int]:
    return {"x": 1}


def take(a: int, *rest: int, k: int = 0) -> tuple[int, int, int]:
    return a, len(rest), k


async def main() -> int:
    gen = g()
    print(next(gen))
    print(gen.throw(ValueError(await n(5))))
    with await bag() as b:
        b.total += await n(3)
        b[await n(1)] = await n(2)
        print(b[await n(4)], await n(3) in b)
    x, y = await pair()
    print(x, y)
    for name in await names():
        print(name)
    for key, value in (await table()).items():
        print(key, value)
    print(sorted(await names()), sorted([await n(2), 1], key=lambda v: -v), min(await names(), key=len))
    print(sum(v + 1 for v in [await n(1), 2]), list(map(lambda v: v + 1, [await n(4)])))
    print({**await table(), "y": await n(2)}, [*await names(), "c"], (await n(1), await n(2)))
    print(take(*[await n(1), await n(2)], k=await n(3)), "%d" % 1 if False else (await names())[0])
    print((await names())[await n(0) : await n(1)], (await table()).get("x"))
    match await n(3):
        case 1:
            print("one")
        case other if await n(other) == 3:
            print("three")
    match await pair():
        case (1, text):
            print(text)
    d = await table()
    d |= await table()
    d["k"] = await n(1)
    del d[(await names())[0] if False else "x"]
    print(d)
    print(isinstance(await n(1), int), str(await n(1)), int(await n(2)), len(await names()))
    try:
        try:
            raise ExceptionGroup("g", [ValueError(await n(1))])
        except* ValueError as group:
            print(await n(8), len(group.exceptions))
    finally:
        print(await n(9))
    try:
        raise KeyError(await n(1)) from ValueError(await n(2))
    except KeyError as error:
        print(error, error.__cause__)
    print(1 < await n(2) < await n(1), -await n(1), await n(2) ** 2, await n(7) // 2, await n(1) == True)
    s = {1} | {await n(2)}
    s.add(await n(3))
    print(len(s), str(await n(1)), print(await n(1), sep="", end="\n"))
    print(b.items.setdefault("q", await n(1)), b.items)
    for index in range(await n(1), await n(3)):
        print(index)
    print([[await n(i + j) for i in range(2)] for j in range(2)])
    print(next(iter([await n(1)]), await n(5)), any([await n(0), 1]), abs(await n(-3)), round(2.5, await n(0)))
    return 0


try:
    main().send(None)
except StopIteration as stop:
    print("done")
