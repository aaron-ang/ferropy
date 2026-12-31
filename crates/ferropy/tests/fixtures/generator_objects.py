from collections.abc import Callable, Generator, Iterable, Iterator


class Count:
    def __init__(self, stop: int) -> None:
        self.at = 0
        self.stop = stop

    def __iter__(self) -> "Count":
        return self

    def __next__(self) -> int:
        if self.at == self.stop:
            raise StopIteration
        self.at += 1
        return self.at


class Same(Count):
    def __eq__(self, other: object) -> bool:
        print("eq")
        return True

    def __hash__(self) -> int:
        print("hash")
        return 7

    def __len__(self) -> int:
        print("len")
        return 0


class Loud(Count):
    def __bool__(self) -> bool:
        raise ValueError("no truth")

    def __del__(self) -> None:
        print("del", self.stop)


def hold(it: Iterator[int]) -> list[Iterator[int]]:
    return [it]


def narrowed(x: Iterator[int] | int) -> str:
    if isinstance(x, Count):
        return f"count {x.stop}"
    if isinstance(x, int):
        return "int"
    return "other"


class Box:
    def __init__(self, it: Iterator[int]) -> None:
        self.it = it
        self.more: list[Iterator[int]] = []


def gen(name: str) -> Generator[int]:
    try:
        yield 1
        yield 2
    except GeneratorExit:
        print("exit", name)
        raise
    finally:
        print("finally", name)


def cached(table: dict[str, Generator[int]], name: str) -> Generator[int]:
    if name not in table:
        table[name] = gen(name)
    return table[name]


def main() -> None:
    same = Same(3)
    held = hold(same)
    print(held[0] is same, held[0] == same, held == [same], same in held)
    print(held[0] == iter([1]))
    print(len({held[0]: 1, same: 2}), hash(held[0]) == hash(same))
    print("t" if held[0] else "f", not held[0], bool(held[0]))
    loud = hold(Loud(2))
    try:
        if loud[0]:
            print("never")
    except ValueError as error:
        print(error)
    try:
        print(any(loud))
    except ValueError as error:
        print(error)
    try:
        print(list(filter(None, loud)))
    except ValueError as error:
        print(error)
    loud.clear()
    print(narrowed(Count(5)), narrowed(3), narrowed(gen("n")))
    box = Box(gen("box"))
    print(next(box.it))
    box.more.append(gen("more"))
    next(box.more[0])
    box.it = iter([4])
    print("replaced", box == Box(iter([4])), box == box)
    box.more[0] = gen("fresh")
    print("set")
    table: dict[str, Generator[int]] = {}
    print(next(cached(table, "a")), next(cached(table, "a")), len(table))
    table["a"] = gen("again")
    print("over")
    del table["a"]
    cached(table, "b").close()
    cached(table, "c")
    next(table["c"])
    popped = table.pop("c")
    print(popped is table.get("c"), table.get("zz"))
    popped.close()
    print(next(table["b"], -1), next(popped, -2))
    try:
        gen("throw").throw(ValueError("thrown"))
    except ValueError as error:
        print(error)
    values = [gen("v1"), gen("v2")]
    for v in values:
        next(v)
    values.reverse()
    values.clear()
    print("cleared")


def self_cycle() -> None:
    xs: list[Iterator[int]] = []

    def body() -> Iterator[int]:
        yield len(xs)

    xs.append(body())
    print(next(xs[0]))
    xs.clear()


main()
self_cycle()
