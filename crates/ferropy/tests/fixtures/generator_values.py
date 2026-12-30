from collections.abc import Generator


class Box:
    def __init__(self, n: int) -> None:
        self.n = n

    def add(self, m: int) -> int:
        self.n += m
        return self.n


def show(a: int, b: int, *rest: int, key: int = 0) -> int:
    print(a, b, rest, key)
    return a + b + len(rest) + key


def places() -> Generator[str, int, int]:
    x: int = yield "ann"
    print(x + (yield "binop"))
    print((yield "left") - (yield "right"))
    y = show((yield "a"), (yield "b"), (yield "c"), key=(yield "k"))
    items = [(yield "l0"), (yield "l1")]
    items[(yield "index")] = yield "value"
    items[(yield "aug index")] += yield "aug"
    print(items, items[(yield "sub")], items[(yield "lo") : (yield "hi")])
    d = {(yield "key"): (yield "val")}
    print(d, ((yield "t0"), (yield "t1")), len({(yield "s0"), (yield "s1")}))
    if (yield "if") > 2:
        print("big")
    elif (yield "elif") > 1:
        print("mid")
    while (yield "while") > 0:
        print("loop")
    print(f"{(yield 'f')} and {(yield 'f2'):>5}")
    box = Box((yield "ctor"))
    print(box.add((yield "method")))
    box.n = yield "attr"
    box.n += yield "augattr"
    print(box.n)
    print((yield "cond1") if (yield "cond") > 0 else (yield "cond2"))
    print((yield "and") > 0 and (yield "and2") > 0)
    print((yield "or") > 0 or (yield "or2") > 0)
    print(1 < (yield "chain") < (yield "chain2") < 10)
    if (z := (yield "walrus")) > 1:
        print("z", z)
    for i in range((yield "range")):
        print("i", i)
    assert (yield "assert") > 0, "msg"
    print([n * 2 for n in range((yield "comp"))])
    print(sorted(n for n in [(yield "genexp")]))
    print(max((yield "m1"), (yield "m2")), abs((yield "abs")), str((yield "str")))
    print(-(yield "neg"), not (yield "not"))
    p, q = (yield "p"), (yield "q")
    print(p, q, y)
    match (yield "match"):
        case 1:
            print("one")
        case other:
            print("other", other)

    def inner(v: int = (yield "inner")) -> int:
        return v

    print(inner())
    items.append((yield "append"))
    print(items, (yield "in") in items)
    del items[(yield "del")]
    try:
        raise ValueError((yield "raise"))
    except ValueError as error:
        print(error, (yield "handler"))
    print("end", end=str((yield "end")) + "\n")
    return (yield "ret") + x


g = places()
name = next(g)
n = 0
script = [3, 1, 2, 0, 1]
while True:
    try:
        print(name, end=": ")
        value = (
            script[n % 5]
            if name not in ("index", "aug index", "sub", "del", "while")
            else 0
        )
        n += 1
        name = g.send(value)
    except StopIteration as stop:
        total: int = stop.value
        print("total", total)
        break
