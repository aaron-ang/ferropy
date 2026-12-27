from collections.abc import Iterator

items: list[int] = [1, 2, 3]
table: dict[str, int] = {"a": 1, "b": 2}




def each(xs: list[int]) -> Iterator[int]:
    for x in xs:
        yield x


def ends(xs: list[int]) -> Iterator[int]:
    first = xs[0]
    n = len(xs)
    yield first
    yield n
    yield len(xs)
    yield xs[0]


def keys() -> Iterator[str]:
    for k in table:
        yield k


def total() -> Iterator[int]:
    count = 0
    for x in items:
        count += x
        yield count
        yield len(items)


def raises() -> Iterator[int]:
    raise ValueError("now")
    yield 1


def text(s: str) -> Iterator[str]:
    s += "x"
    yield s
    s += "y"
    yield s


def nested_try(n: int) -> Iterator[int]:
    for i in range(n):
        try:
            if i == 1:
                continue
            yield i
            if i == 2:
                break
        finally:
            print("f", i)
            yield 100 + i
    print("end")


def reraise() -> Iterator[int]:
    try:
        yield 1
        raise ValueError("x")
    except ValueError:
        yield 2
        raise


def selfish() -> Iterator[int]:
    yield 1
    for x in me:
        yield x


xs = [1, 2]
for x in each(xs):
    print(x)
    if x < 6:
        xs.append(x + 4)
ys = [1, 2]
for y in ends(ys):
    ys.append(9)
    ys[0] = 7
    print(y)
try:
    for k in keys():
        print(k)
        table[k + "z"] = 3
except RuntimeError as e:
    print("changed")
for t in total():
    if t < 4:
        items.append(t)
    print(t)
r = raises()
print("made")
try:
    for x in r:
        print(x)
except ValueError as e:
    print(e)
print([s for s in text("a")])
print([i for i in nested_try(5)])
try:
    for x in reraise():
        print(x)
except ValueError as e:
    print("re", e)
me = selfish()
try:
    for x in me:
        print(x)
except ValueError as e:
    print(e)
