from collections.abc import Generator, Iterable


class Count:
    def __init__(self, n: int) -> None:
        self.n = n

    def __iter__(self) -> "Count":
        return self

    def __next__(self) -> int:
        if self.n == 0:
            raise StopIteration("fin")
        self.n -= 1
        return self.n


def over(items: Iterable[int]) -> Generator[int, None, None]:
    try:
        yield from items
    except AttributeError:
        print("AttributeError")
    except ValueError as error:
        print("ValueError", error)
    yield 100


def items() -> Generator[int, None, str]:
    yield from Count(2)
    yield from [1, 2]
    yield from b"a"
    return "x"


for i in items():
    print(i)
for source in ([1, 2, 3], [4, 5]):
    g = over(source)
    print(next(g), next(g), g.send(None))
    h = over(source)
    print(next(h), h.throw(ValueError("v")))
    h.close()
g = over(Count(3))
print(next(g), g.send(None))
g = over(Count(3))
print(next(g), g.throw(ValueError("w")))


class Node:
    def __init__(self, value: int, kids: "list[Node]") -> None:
        self.value = value
        self.kids = kids

    def walk(self) -> Generator[int, None, int]:
        yield self.value
        total = 1
        for kid in self.kids:
            total += yield from kid.walk()
        return total


def main() -> Generator[int, None, None]:
    size = yield from Node(1, [Node(2, [Node(3, [])]), Node(4, [])]).walk()
    print("size", size)
    unused = yield from items2()
    print(unused is None)


def items2() -> Generator[int]:
    yield 9


for value in main():
    print(value)


def reenter() -> Generator[int]:
    yield 1
    for call in range(4):
        try:
            if call == 0:
                next(me)
            elif call == 1:
                me.send(None)
            elif call == 2:
                me.throw(KeyError())
            else:
                me.close()
        except ValueError:
            print("ValueError", call)
    yield 2


me = reenter()
print(next(me), next(me))


def ident(e: Exception) -> Generator[int]:
    try:
        yield 1
    except Exception as caught:
        print(caught is e)
        raise


err = ValueError("same")
i2 = ident(err)
next(i2)
try:
    i2.throw(err)
except ValueError as caught:
    print(caught is err)


class Mine(Exception):
    def __init__(self, n: int = 3) -> None:
        super().__init__(n)
        self.n = n


def mine() -> Generator[int]:
    while True:
        try:
            yield 1
        except Mine as error:
            print("mine", error.n)


m = mine()
next(m)
print(m.throw(Mine), m.throw(Mine(8)))


def fun(k: int) -> Generator[int, int, int]:
    def helper() -> int:
        return k

    a = 0
    try:
        a = yield helper()
        a = yield from fun2()
    except* ValueError:
        print("star", a)
    x = [i for i in range((yield 5))]
    print(x)
    with_value = (yield 1) if a else (yield 2)
    return with_value


def fun2() -> Generator[int, int, int]:
    b = yield 8
    return b * 2


async_like = fun(3)
print(next(async_like), async_like.send(4), async_like.send(6))
print(async_like.send(3))
try:
    async_like.send(9)
except StopIteration as stop:
    r: int = stop.value
    print(r)
f2 = fun(3)
next(f2)
print(f2.throw(ValueError("q")))


def typed(data: list[int] | None) -> Generator[int, None, list[int]]:
    out: list[int] = []
    for d in [] if data is None else data:
        out.append(d)
        yield d
    return out


def use() -> Generator[int, None, None]:
    result: list[int] = yield from typed([1, 2])
    result.append(3)
    print(result, (yield from typed([5])))
    for i in (yield from typed([7, 8])):
        print("i", i)
    if (yield from typed([9])):
        print("truthy")
    yield from typed(None)
    a, *b = yield from typed([1, 2, 3])
    print(a, b)
    return


for q in use():
    print(q)


def typed_sum() -> Generator[int, None, int]:
    yield 1
    return 2


# A `StopIteration` thrown into a finished generator ends the `yield from`.
def ended(steps: Generator[int, None, int]) -> Generator[int, None, None]:
    last: int = yield from steps
    print("last", last)
    yield 3


steps = typed_sum()
e = ended(steps)
next(e)
steps.close()
print(e.throw(StopIteration(4)))


# A `StopIteration` from the iterator ends the `yield from`, but one from
# `__iter__` is raised.
def stops(n: int) -> int:
    if n == 2:
        raise StopIteration(12)
    return n


def mapped() -> Generator[int, None, None]:
    yield from map(stops, [1, 2, 3])
    yield 9


for item in mapped():
    print("mapped", item)


class Unready:
    def __iter__(self) -> "Unready":
        raise StopIteration(42)

    def __next__(self) -> int:
        return 0


def starts() -> Generator[int, None, None]:
    try:
        yield from Unready()
    except StopIteration as stop:
        print("not started", stop.args)
        yield 1


for item in starts():
    print("starts", item)
