from typing import Callable


class Fact:
    def __init__(self, k: int) -> None:
        self.k = k

    def __call__(self, n: int, m: int = 3) -> int:
        return n * self.k + m


class Sub(Fact):
    def __call__(self, n: int, m: int = 4) -> int:
        return -super().__call__(n, m)


class Loud:
    def __init__(self, name: str) -> None:
        self.name = name

    def __call__(self, n: int) -> int:
        print(self.name, n)
        return n

    def __repr__(self) -> str:
        return f"Loud({self.name})"

    def __eq__(self, other: object) -> bool:
        print("eq")
        return isinstance(other, Loud) and other.name == self.name

    def __hash__(self) -> int:
        return hash(self.name)

    def __bool__(self) -> bool:
        print("bool")
        return self.name != "x"


def apply(f: Callable[[int], int]) -> int:
    return f(1) + f(2)


def keep(f: Callable[..., int]) -> Callable[..., int]:
    return f


def make(k: int) -> Callable[[int], int]:
    if k:
        return Fact(k)
    return Sub(2)


def pick(k: int) -> Fact | Loud:
    return Fact(3) if k else Loud("p")


def maybe(f: Callable[[int], int] | None) -> int:
    return f(1) if f else 0


class Holder:
    def __init__(self, f: Callable[[int], int]) -> None:
        self.f = f


print(apply(Fact(10)), apply(Sub(10)), apply(Loud("a")))
print(keep(Fact(2))(5, m=1), make(3)(1), make(0)(1))
g: Callable[[int], int] = Fact(7)
print(g(1))
fs: list[Callable[[int], int]] = [Fact(1), abs, lambda x: x, Loud("q")]
for f in fs:
    print(f(4))
print(fs[3], str(fs[3]), repr(fs[3]), f"{fs[3]!r} {fs[3]}")
print(sorted([3, 1, 2], key=Loud("k")), sorted([3, 1, 2], key=Sub(1)))
print(max([3, 1, 2], key=Sub(1)), list(map(Fact(2), [1, 2])), list(filter(Loud("f"), [0, 1])))
print(apply(pick(0)), apply(pick(1)))
print(list(map(pick(0), [5])))
print(maybe(Loud("x")), maybe(Loud("y")), maybe(None), maybe(Fact(1)))
h = Holder(Loud("h"))
print(h.f(3), h.f)
print(bool(fs[3]), fs[3] == Loud("q"), fs[3] in [Loud("q")], {fs[3]: 1}[Loud("q")])
a = Fact(5)
b: Callable[[int], int] = a
print(b is a, isinstance(b, Fact), type(b) is Fact)
k: Callable[[int], int] | None = None
k = a
print(k(2))
