from collections.abc import Generator


def none_ok() -> Generator[int, int, None]:
    x = yield 1
    print("x", x)
    return None


def early(n: int) -> Generator[int, None, int | None]:
    if n == 0:
        return
    yield n
    if n == 1:
        return n
    if n == 2:
        return None


for n in range(4):
    g = early(n)
    try:
        print(next(g))
        next(g)
    except StopIteration as stop:
        v: int | None = stop.value
        print(n, v, stop.args)


def conv() -> Generator[int, float, tuple[int, str]]:
    total = 0.0
    total += yield 1
    total += yield 2
    print(total)
    return (1, "z")


g2 = conv()
next(g2)
g2.send(1)
try:
    g2.send(True)
except StopIteration as stop:
    pair: tuple[int, str] = stop.value
    print(pair, pair[0] + 1)
    print(stop)
    raw: object = stop.value
    print(raw)


class Acc:
    def __init__(self) -> None:
        self.total = 0

    def run(self) -> Generator[int, int, "Acc"]:
        while self.total < 10:
            self.total += yield self.total
        return self


acc = Acc()
r = acc.run()
next(r)
try:
    while True:
        print(r.send(4))
except StopIteration as stop:
    same: Acc = stop.value
    print(same is acc, same.total)


def nested() -> Generator[str, str, list[str]]:
    seen: list[str] = []
    try:
        try:
            while True:
                seen.append((yield f"{len(seen)}"))
        except KeyError:
            seen.append("key")
            seen.append((yield "handler"))
        finally:
            seen.append((yield "finally"))
    except RuntimeError as error:
        seen.append(str(error))
    return seen


ns = nested()
print(next(ns), ns.send("a"), ns.send("b"), ns.throw(KeyError("k")), ns.send("h"))
try:
    ns.throw(RuntimeError("rt"))
except StopIteration as stop:
    got: list[str] = stop.value
    print(got)


def takes(g: Generator[int, str, bool]) -> bool:
    next(g)
    try:
        g.send("hi")
    except StopIteration as stop:
        flag: bool = stop.value
        return flag
    return False


def flagger() -> Generator[int, str, bool]:
    s = yield 0
    return s == "hi"


print(takes(flagger()))
flagger().close()


def make() -> Generator[int, str, bool]:
    return flagger()


print(next(make()))
made = make()
next(made)
closed = made.close()
print(closed)


def dropped() -> Generator[int, list[int], None]:
    while True:
        items = yield 0
        items.append(1)


dr = dropped()
next(dr)
xs = [0]
dr.send(xs)
dr.send(xs)
print(xs)


def deep(n: int) -> Generator[int, int, int]:
    if n == 0:
        got = yield 0
        return got
    below = yield from deep(n - 1)
    return below + 1


dd = deep(50)
next(dd)
try:
    dd.send(7)
except StopIteration as stop:
    depth: int = stop.value
    print(depth)


def cl() -> Generator[int, None, None]:
    try:
        yield from inner()
    finally:
        print("outer closed")


def inner() -> Generator[int, None, str]:
    try:
        yield 1
    finally:
        print("inner closed")
    return "s"


z = cl()
next(z)
z.close()
z = cl()
next(z)
try:
    z.throw(GeneratorExit)
except GeneratorExit:
    print("GeneratorExit")
del z


def deco() -> Generator[int, int, None]:
    v = yield 3
    print([v + k for k in range(2)])
    print(v if v else 0)


de = deco()
print(next(de))
try:
    de.send(5)
except StopIteration:
    print("done")
print(StopIteration(3), StopIteration(3, 4).args)
