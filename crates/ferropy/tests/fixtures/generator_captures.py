from collections.abc import Callable, Iterator


class Oops(Exception):
    def __init__(self, action: Callable[[int], int]) -> None:
        super().__init__("oops")
        self.action = action


def apply(f: Callable[[int], int], n: int) -> int:
    return f(n)


def make(k: int, fs: list[Callable[[int], int]]) -> Iterator[int]:
    gen = (f(k) for f in fs)
    k += 1
    return gen


def twice(n: int) -> int:
    return n * 2


for r in make(10, [twice, lambda y: y + 1, abs]):
    print(r)


def nested(n: int) -> Iterator[int]:
    g = (apply(lambda z: z * a, n) for a in (b + 1 for b in range(n)) if a % 2)
    n = 7
    return g


for r in nested(4):
    print("n", r)


def param(f: Callable[[int], int], xs: list[int]) -> Iterator[int]:
    return (f(x) + apply(f, x) for x in xs)


for r in param(twice, [1, 2]):
    print("p", r)
off = 5
for r in param(lambda v: v + off, [1, 2]):
    print("p", r)


def outer(f: Callable[[int], int], n: int) -> Iterator[int]:
    return (f(a) for a in (f(b) for b in range(n)))


for r in outer(twice, 3):
    print("o", r)


def held() -> Iterator[Callable[[int], int]]:
    g: Iterator[Callable[[int], int]] = (h for h in [twice, apply_one])
    return g


def apply_one(n: int) -> int:
    return n + 1


for h in held():
    print(h(3))


def fail(kind: int) -> None:
    f: Callable[[int], int] = lambda v: v - kind
    raise Oops(f)


try:
    fail(3)
except Oops as e:
    act = e.action
    acts = (act(i) + e.action(i) for i in range(3))
    for r in acts:
        print(e, r)


def text(chunks: list[bytes]) -> Iterator[str]:
    return (c.decode() for c in chunks)


t = text([b"ok", b"\xff", b"no"])
try:
    for s in t:
        print(s)
except UnicodeDecodeError as err:
    print(len(err.args))
for s in t:
    print("never", s)


def matched(es: list[Exception]) -> Iterator[int]:
    for e in es:
        match e:
            case Oops(action=a):
                yield a(1)
                print([a(i) for i in range(2)])
            case ValueError(args=()):
                yield -1
            case ValueError(args=xs):
                yield len(xs)
            case _:
                yield 0


for r in matched([Oops(twice), ValueError(), ValueError(1, 2), KeyError()]):
    print("m", r)
