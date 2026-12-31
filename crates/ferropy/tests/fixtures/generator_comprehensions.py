from collections.abc import Iterable, Iterator


def total(xs: Iterable[int]) -> int:
    return sum(xs)


def hold(xs: Iterator[int]) -> list[Iterator[int]]:
    return [xs]


def closing(n: int) -> Iterator[int]:
    try:
        yield n
        yield n + 1
    finally:
        print("closed", n)


r = [0, 1, 2]
rows: list[list[int]] = [[1, 2], [3], []]
print([total(x + len(row) for x in row) for row in rows])
nested = [[(a + b for a in r for b in [n, m]) for m in [0, 1]] for n in r]
print([[list(g) for g in inner] for inner in nested])
gens = [(n * m for m in r) for n in r]
print([list(g) for g in gens])
print([list(g) for g in list((n * m for m in r) for n in r)])
print([list(g) for g in ((n * m for m in r) for n in r)])
print([list(z) for z in [zip((n * m for m in r), r) for n in r]])
print([list(z) for z in [enumerate(n * m for m in r) for n in r]])
print([list(z) for z in [map(str, (n * m for m in r)) for n in r]])
print([list(z) for z in [filter(None, (n * m for m in r)) for n in r]])
print([list(z) for z in [iter(n * m for m in r) for n in r]])
print([list(z) for z in [(m for m in (n * k for k in r)) for n in r]])
print([list(z) for z in [(a + b for a in r for b in [n, m]) for n in r for m in r if m < 2]])
print([[list(g) for g in inner] for inner in [[(n * m * k for k in r) for m in r] for n in r]])
print({k: list(v) for k, v in {n: (n + m for m in r) for n in r}.items()})
print([sorted(list(g)) for g in {(n + m for m in r) for n in [4]}])
print([sum(sum(n * m * k for k in r) for m in r) for n in r])
late = [(sum(n * m * k for k in r) for m in r) for n in r]
print([list(g) for g in late])
pairs = [(f"{a}{b}{c}" for c in "xy") for a, b in [("p", 1), ("q", 2)]]
print([list(g) for g in pairs])
print([[next(h), next(h)] for g in [hold(n + m for m in r) for n in r] for h in g])
opened = [(x + n for x in closing(n)) for n in r]
print([next(g) for g in opened])
opened.pop()
print("popped")
opened.clear()


def lazily(ns: list[int]) -> Iterator[Iterator[int]]:
    return ((n * m for m in r) for n in ns)


it = lazily([1, 2])
a = next(it)
print(next(a), next(a))
b = next(it)
print(next(a), list(b))
words = [[(w + c for c in "ab") for w in ws] for ws in [["x", ""], ["y", "z"]]]
print([[list(g) for g in inner] for inner in words])


def boxed(n: float | str) -> str:
    return f"{n}"


values: list[float | str] = [1.5, "s", 2]
print([list(g) for g in [(boxed(v) for _ in range(2)) for v in values]])
loop: list[Iterator[int]] = []
for g in ((n + m for m in r) for n in r):
    loop.append(g)
print([list(g) for g in loop])
print([total(x for x in range(n)) for n in r])
seen = [n for n in r if any(n == m for m in r)]
print(seen, [f(1) for f in [abs]])
optional: list[int | None] = [1, None]
print([sum(x + m for m in [1, 2]) for x in optional if x is not None])
print([list(g) for g in [(m for m in [1, 2] if x is not None) for x in optional]])
