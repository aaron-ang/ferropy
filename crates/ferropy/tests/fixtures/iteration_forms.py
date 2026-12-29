from collections.abc import Iterable, Iterator


def say(n: int) -> int:
    print("say", n)
    return n


def gen(n: int) -> Iterator[int]:
    for i in range(n):
        print("yield", i)
        yield i


def membership() -> None:
    d = {1: "a", 2: "b"}
    print(say(3) in range(say(5)), say(7) not in range(say(5)))
    print(2 in d.keys(), 3 in d.keys(), "b" in d.values(), "c" in d.values())
    print((1, "a") in d.items(), (1, "b") in d.items(), (3, "a") in d.items())
    print(2 in gen(4))
    g = gen(4)
    print(1 in g)
    print(next(g))
    print(9 in (y * y for y in range(4)))
    needle = 3
    haystack = 5
    print(needle in range(haystack), needle in range(needle))


def unpack(items: Iterable[int]) -> None:
    a, b, *c = range(5)
    print(a, b, c)
    x, y = {1: 2, 3: 4}.items()
    print(x, y)
    first, second = gen(2)
    print(first, second)
    [third, *rest] = items
    print(third, rest)
    p, q = (n * 2 for n in items)
    print(p, q)


def targets() -> None:
    r = iter(range(3))
    print(next(r), next(r))
    k = iter({"k": 1}.keys())
    print(next(k))
    items: dict[str, int] = {}
    for items["a"] in range(3):
        print(items)


membership()
unpack([7, 8])
targets()
