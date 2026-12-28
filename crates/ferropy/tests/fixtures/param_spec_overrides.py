from collections.abc import Callable
from typing import Generic, ParamSpec, TypeVar

P = ParamSpec("P")
T = TypeVar("T")


class H(Generic[P]):
    def handle(self, *a: P.args, **k: P.kwargs) -> str:
        return f"H{len(a)}{len(k)}"

    def twice(self, *a: P.args, **k: P.kwargs) -> str:
        return self.handle(*a, **k) + self.handle(*a, **k)

    @staticmethod
    def st(*a: int) -> int:
        return len(a)


class Move(H[[int, int]]):
    def handle(self, x: int, y: int = 5) -> str:
        return f"M{x}{y}"


class Say(H[[str]]):
    def handle(self, s: str) -> str:
        return s


class One(H[[int]]):
    def handle(self, n: int) -> str:
        return f"O{n}"


class Lst(H[[list[int]]]):
    def handle(self, n: list[int]) -> str:
        n.append(1)
        return f"L{n}"


class Fn(H[[Callable[[int], int]]]):
    def handle(self, n: Callable[[int], int]) -> str:
        return f"F{n(3)}"


def arg(s: str) -> int:
    print("arg", s)
    return len(s)


def move(h: H[[int, int]]) -> str:
    t = (1, 2)
    xs = [7, 8]
    return (
        h.handle(arg("a"), arg("bb"))
        + h.handle(*t)
        + h.handle(*xs)
        + h.handle(arg("c"), *[4])
        + h.twice(3, 4)
        + h.twice(*t)
    )


def say(h: H[[str]]) -> str:
    return h.handle("abc") + h.twice(*["x"])


def one(h: H[[int]]) -> str:
    return h.handle(True) + h.twice(True) + h.handle(*(False,))


def fwd(h: H[P], *a: P.args, **k: P.kwargs) -> str:
    return h.handle(*a, **k) + h.twice(*a, **k)


def same(x: int) -> int:
    return x + 1


print(move(Move()), move(H()))
print(say(Say()), say(H()))
print(one(One()), one(H()))
print(fwd(Move(), 1, 2), fwd(Say(), "q"), fwd(One(), 9), fwd(H[[int]](), 9))
ys = [0]
print(fwd(Lst(), ys), ys)
print(Move().twice(1, 2), Say().twice("s"))


def st(h: H[[int]]) -> int:
    return h.st(*[1, 2]) + h.st(1, *[2])


print(st(One()))


class Box(Generic[P, T]):
    def __init__(self, f: Callable[P, T], v: T) -> None:
        self.f = f
        self.v = v


class Words(Box[[int], str]):
    def rename(self) -> str:
        self.v = "new"
        return self.v + self.f(2)


words = Words(lambda n: "s" * n, "old")
print(words.v, words.rename(), words.v)


class Plain:
    def f(self, x: int, y: int = 7, *, z: int = 0) -> str:
        return f"B{x}{y}{z}"

    def g(self, *xs: int, **k: int) -> int:
        return len(xs) + len(k)

    def h(self, x: int, y: int = 1) -> int:
        return x + y


class Louder(Plain):
    def f(self, x: int, y: int = 8, *, z: int = 1, w: int = 2) -> str:
        return f"S{x}{y}{z}{w}"

    def g(self, *xs: int, **k: int) -> int:
        return len(xs) * 10 + len(k)

    def h(self, x: int, y: int = 1, z: int = 2) -> int:
        return x * y * z


def go(b: Plain) -> None:
    t = (1, 2)
    d = {"z": 4}
    print(
        b.f(*t),
        b.f(*t, z=3),
        b.f(*[2], z=len(d)),
        b.f(*[3]),
        b.g(*[1, 2], **d),
        b.g(5, *(6,), q=1),
    )
    xs: list[int] = [1, 2, 3]
    try:
        print(b.h(*xs))
    except TypeError:
        print("err")


go(Plain())
go(Louder())


class Handler(Generic[P]):
    def handle(self, *a: P.args, **k: P.kwargs) -> int:
        return 0

    def both(self, *a: P.args, **k: P.kwargs) -> int:
        return self.handle(*a, **k)


class Total(Handler[[int, int]]):
    def handle(self, x: int, y: int) -> int:
        return x + y


class Length(Handler[[str]]):
    def handle(self, s: str) -> int:
        return len(s)


def total(h: Handler[[int, int]]) -> int:
    return h.handle(3, 1) + h.both(True, 2)


def anything(h: Handler[...], xs: list[int]) -> int:
    return h.handle(*xs, z=arg("z"))


print(total(Total()), Total().handle(True, 2), total(Handler()))
print(anything(Handler(), [1]))
try:
    print(anything(Length(), [1]))
except TypeError:
    print("TypeError")
