from collections.abc import Generator, Iterable, Iterator

def typed(x: int | str) -> Iterator[str]:
    if isinstance(x, int):
        yield str(x + 1)
    else:
        yield x + "!"


def swaps(xs: list[int]) -> Iterator[list[int]]:
    for i in range(len(xs)):
        for j in range(i):
            xs[i], xs[j] = xs[j], xs[i]
            yield xs
            xs[i], xs[j] = xs[j], xs[i]


def perms(xs: list[int], k: int) -> Iterator[list[int]]:
    if k == len(xs):
        yield xs[:]
        return
    for i in range(k, len(xs)):
        xs[k], xs[i] = xs[i], xs[k]
        yield from perms(xs, k + 1)
        xs[k], xs[i] = xs[i], xs[k]


def primes(limit: int) -> Iterator[int]:
    found: list[int] = []
    for n in range(2, limit):
        if all_ok(found, n):
            found.append(n)
            yield n


def all_ok(found: list[int], n: int) -> bool:
    for p in found:
        if n % p == 0:
            return False
    return True


def loops(n: int) -> Iterator[int]:
    while True:
        n -= 1
        if n < 0:
            break
        if n % 2:
            continue
        yield n
    for i in range(1):
        yield i


def fails_in_finally() -> Iterator[int]:
    try:
        yield 1
        raise ValueError("a")
    finally:
        yield 2
        print("done")


def in_except() -> Iterator[str]:
    try:
        raise KeyError("k")
    except KeyError as e:
        yield "caught"
        yield str(e)
    yield "after"


def conv(xs: Iterable[int]) -> Iterable[float]:
    for x in xs:
        yield x / 2


def defaults(a: int = 3, *, b: str = "z") -> Iterator[str]:
    for _ in range(a):
        yield b


def bare() -> Generator[int]:
    yield 5


def floats() -> Iterator[float]:
    yield 1
    yield 2.5
    yield True


def outer(n: int) -> Iterator[int]:
    def inner(k: int) -> Iterator[int]:
        for i in range(k):
            yield i + n

    n += 1
    yield from inner(2)
    n += 10
    it = inner(2)
    for v in it:
        yield v
        n += 100


def gen_expr(xs: list[int]) -> Iterator[int]:
    big = (x * 10 for x in xs)
    yield from big
    yield from [y for y in xs if y > 1]
    yield max(xs)


def recursive_error(n: int) -> Iterator[int]:
    if n == 0:
        raise ValueError("deep")
    yield n
    yield from recursive_error(n - 1)


def matches(values: list[int], label: str | None) -> Iterator[str]:
    match values:
        case []:
            yield "empty"
        case [0, *rest] if rest:
            yield "zero"
            yield f"{rest}"
        case [only]:
            yield str(only)
            return
        case [first, *_]:
            yield str(first)
    match label:
        case None:
            yield "none"
        case "a" | "b" as short:
            yield short
            short = "changed"
            yield short
        case other:
            yield other + "!"


def skips(values: list[int]) -> Iterator[int]:
    value = 0
    for value in values:
        match value:
            case 0:
                continue
            case 9:
                break
            case even if even % 2 == 0:
                yield even
            case odd:
                yield -odd
    else:
        yield 100
        yield 101
    while value > 5:
        value -= 1
        if value == 6:
            break
    else:
        try:
            yield 200
        finally:
            print("closed")
    yield value


def asserts(n: int | None) -> Iterator[int]:
    try:
        assert n is not None, "none"
        yield n
        assert n > 1, f"small {n}"
        yield n + 1
    except AssertionError as error:
        print(error)
        yield -1


def assigns(n: int) -> Iterator[int]:
    yield (top := n + 1)
    while (top := top - 1) > 1:
        yield top
    yield from (items := [top, n])
    items.append(5)
    yield len(items)


print([s for s in typed(1)], [s for s in typed("a")])
print([[*x] for x in swaps([1, 2, 3])])
print([p for p in perms([1, 2, 3], 0)])
print([p for p in primes(40)])
print([p for p in loops(7)])
try:
    for v in fails_in_finally():
        print(v)
except ValueError as e:
    print("got", e)
print([s for s in in_except()])
print([s for s in conv([1, 2])], [s for s in conv(range(2))])
print([s for s in defaults()], [s for s in defaults(1, b="q")], [s for s in bare()], [s for s in floats()])
print([s for s in outer(5)])
print([s for s in gen_expr([1, 2])])
try:
    for v in recursive_error(3):
        print(v)
except ValueError as e:
    print(e)
a = primes(10)
b = a
for v in a:
    print(v, end=" ")
    for v2 in b:
        print("b", v2)
        break
print(sorted(primes(20)), sorted(set(primes(4))), min(primes(9)))
print([s for s in matches([], None)], [s for s in matches([0, 1], "a")])
print([s for s in matches([4], "b")], [s for s in matches([4, 5], "long")])
print([n for n in skips([0, 1, 2])], [n for n in skips([3, 9, 4])])
for n in skips([4]):
    if n == 200:
        break
print([n for n in asserts(None)], [n for n in asserts(1)], [n for n in asserts(2)])
print([n for n in assigns(3)])
