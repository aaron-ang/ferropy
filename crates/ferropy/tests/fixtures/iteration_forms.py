from collections.abc import Iterable, Iterator


def gen(n: int) -> Iterator[int]:
    for i in range(n):
        print("yield", i)
        yield i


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


unpack([7, 8])
targets()
