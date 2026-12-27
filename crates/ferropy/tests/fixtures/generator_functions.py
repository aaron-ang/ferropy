from collections.abc import Generator, Iterable, Iterator


def count(n: int) -> Iterator[int]:
    i = 0
    while i < n:
        yield i
        i += 1


def firsts(items: list[str]) -> Generator[str, None, None]:
    """Yield the first characters."""
    for item in items:
        if not item:
            continue
        if item == "stop":
            return
        yield item[0]


def tree(depth: int) -> Iterator[str]:
    if depth == 0:
        yield "leaf"
        return
    yield from tree(depth - 1)
    yield f"node {depth}"
    for name in tree(depth - 1):
        yield name + "'"


def chain(a: Iterable[int], b: Iterable[int]) -> Iterable[int]:
    yield from a
    yield from b


def everything(d: dict[str, int], s: set[int], t: tuple[int, ...]) -> Iterator[int | str]:
    yield from d
    yield from d.values()
    yield from s
    yield from t
    yield from range(2)
    yield from "ab"
    yield from [7]
    yield from (n * 2 for n in t)


def pairs(d: dict[str, int]) -> Iterator[tuple[str, int]]:
    for key, value in d.items():
        yield key, value


def nothing() -> Iterator[int]:
    return
    yield 1


def nones() -> Iterator[None]:
    yield
    yield None


def cleanup(name: str, fail: bool) -> Iterator[int]:
    try:
        yield 1
        if fail:
            raise ValueError(name)
        yield 2
    except ValueError as error:
        print("handled", error)
        yield 3
    finally:
        print("finally", name)
    print("after", name)


def caught() -> Iterator[int]:
    try:
        yield 1
    except GeneratorExit:
        print("closed")
        raise
    except BaseException:
        print("not here")


def nested() -> Iterator[int]:
    try:
        try:
            yield from cleanup("inner", False)
        finally:
            print("middle")
    finally:
        print("outer")


def broken() -> Iterator[int]:
    try:
        yield 1
    finally:
        raise KeyError("lost")


def ignores() -> Iterator[int]:
    try:
        yield 1
    except GeneratorExit:
        yield 2


def failing() -> Iterator[int]:
    yield 1
    raise ValueError("late")


def lazy(log: list[str]) -> Iterator[int]:
    log.append("started")
    yield 1
    log.append("ended")


def counter() -> list[int]:
    total = 1

    def items(step: int) -> Iterator[int]:
        for i in range(3):
            yield i * step + total

    made = items(10)
    out = [n for n in made]
    total = 5
    late = items(100)
    total = 7
    for n in late:
        out.append(n)
    return out


for n in count(3):
    print(n)
print([c for c in firsts(["abc", "", "xyz", "stop", "never"])])
print([name for name in tree(2)])
print([n for n in chain([1, 2], count(2))], sorted(chain(range(2), {5: 1})), max(count(4)))
print([x for x in everything({"k": 4}, {9}, (1, 2))])
for key, value in pairs({"a": 1, "b": 2}):
    print(key + "!", value + 1)
print([x for x in nothing()], [x for x in nones()])
print([x for x in cleanup("full", False)])
print([x for x in cleanup("raised", True)])
for x in cleanup("left", False):
    break
print("left loop")
for x in caught():
    break
for x in nested():
    break
for x in broken():
    break
for x in ignores():
    break
g = failing()
try:
    for x in g:
        print(x)
except ValueError as error:
    print(error, [x for x in g])
log: list[str] = []
it = lazy(log)
print(log)
for x in it:
    print(x, log)
print(log)
lazy(log)
print(log, counter())
shared = count(5)
for x in shared:
    if x == 1:
        break
print([x for x in shared])
