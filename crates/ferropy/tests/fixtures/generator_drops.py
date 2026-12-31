from collections.abc import Generator, Iterator


class Loud:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)


class Owner:
    shared: Iterator[int] | None = None

    def __init__(self, name: str) -> None:
        self.name = name
        self.it: Iterator[int] | None = None

    def watch(self) -> Iterator[int]:
        try:
            yield 1
        finally:
            print("watch over", self.name)


def body(name: str, log: list[Iterator[int]] | None = None) -> Generator[int]:
    kept = Loud(name)
    try:
        yield 1
        yield 2
    finally:
        print("finally", kept.name, None if log is None else len(log))


def swapping(table: dict[str, Iterator[int]]) -> Iterator[int]:
    try:
        yield 1
    finally:
        print("table", list(table))
        table["new"] = iter([5])


def started(it: Iterator[int]) -> Iterator[int]:
    next(it)
    return it


def raising() -> None:
    held = [started(body("raised"))]
    print(len(held))
    raise ValueError("left")


class Node:
    def __init__(self, it: Iterator[int]) -> None:
        self.it = it


def one(before: list[Iterator[int]]) -> Iterator[int]:
    yield len(before)


def two(node: Node | None) -> Iterator[int]:
    yield 1
    print(node is None)


def main() -> None:
    xs: list[Iterator[int]] = []
    xs.append(started(body("one", xs)))
    xs[0] = iter([1])
    print("assigned")
    xs.append(started(body("two", xs)))
    xs.pop()
    print("popped")
    xs.append(started(body("three", xs)))
    del xs[1]
    print("deleted")
    xs.append(started(body("four", xs)))
    xs.clear()
    print("cleared")
    xs.append(started(body("five", xs)))
    xs[:] = []
    print("sliced")
    table: dict[str, Iterator[int]] = {}
    table["old"] = started(swapping(table))
    table["old"] = iter([2])
    print({key: list(value) for key, value in table.items()})
    table["old"] = started(swapping(table))
    table.clear()
    print(sorted(table))
    owner = Owner("a")
    owner.it = started(body("attribute"))
    owner.it = None
    print("reset")
    owner.it = started(body("object"))
    del owner
    print("gone")
    Owner.shared = started(body("class"))
    Owner.shared = None
    print("class reset")
    other = Owner("b")
    pair = (started(other.watch()), 1)
    del pair
    print("tuple")
    chosen: Iterator[int] | None = started(body("optional"))
    if chosen is not None:
        print(next(chosen))
    chosen = None
    print("none")
    mixed: Iterator[int] | int = started(body("mixed"))
    mixed = 3
    print(mixed)
    nested = [[started(body("nested"))]]
    nested.append([])
    nested[0] = []
    print("nested")
    unstarted: list[Generator[int]] = [body("never")]
    unstarted.clear()
    print("unstarted")


main()
chain: Iterator[int] = iter([1])
for _ in range(50000):
    chain = one([chain])
chain = iter([2])
print("lists")
for _ in range(50000):
    chain = two(Node(chain))
chain = iter([2])
print("nodes")
xs: list[Iterator[int]] = []
for _ in range(50000):
    xs = [one(xs)]
xs = []
print("done")


current: Iterator[int] | None = None
pool: set[Iterator[int]] = set()
table: dict[Iterator[int], int] = {}
row: list[Iterator[int]] = []


def watch(name: str) -> Iterator[int]:
    try:
        yield 1
    finally:
        print(name, current is None, len(pool), len(table), len(row))


def go(it: Iterator[int]) -> Iterator[int]:
    next(it)
    return it


current = go(watch("a"))
current = go(watch("b"))
current = None
pool.add(go(watch("set")))
pool.clear()
pool.add(go(watch("pop")))
pool.pop()
first = go(watch("discard"))
pool.add(first)
pool.discard(first)
print("kept")
del first
second = go(watch("key"))
table[second] = 1
print(second in table, table[second], table.get(iter([1])))
del second
print("in table")
table.clear()
row.extend([go(watch("x")), go(watch("y"))])
row[0], row[1] = row[1], row[0]
row.insert(0, go(watch("z")))
row.remove(row[1])
print("removed")
row[0:1] = []
print("slice")
del row[:]
row += [go(watch("w"))]
row *= 0
print("zero", len(row))
copy = {go(watch("u")): 1}.copy()
copy.popitem()
print("end")
row.append(go(watch("v")))
ys = row.copy()
row.clear()
print(len(ys))
ys.pop()
print(sorted([3, 1], key=lambda n: next(go(iter([0, n])))))
