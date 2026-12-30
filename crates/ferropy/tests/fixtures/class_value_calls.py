from collections.abc import Callable


class A:
    def __init__(self, n: int = 3, *rest: int, tag: str = "t") -> None:
        self.n = n
        self.rest = rest
        self.tag = tag

    def __repr__(self) -> str:
        return f"{type(self).__name__}({self.n}, {self.rest}, {self.tag})"


class B(A):
    pass


class C(A):
    def __init__(self, n: int, *rest: int, tag: str = "c") -> None:
        print("C init")
        super().__init__(n * 2, *rest, tag=tag)

    def __del__(self) -> None:
        print("del", self.n)


class Plain:
    pass


class Err(Exception):
    pass


class Err2(ValueError):
    def __init__(self, code: int) -> None:
        self.number = code


def make(c: type[A], n: int) -> A:
    return c(n, 4, 5, tag="x")


def spread(c: type[A], xs: list[int], **kw: str) -> A:
    return c(*xs, **kw)


for k in (A, B, C):
    print(make(k, 1))
    print(spread(k, [7, 8, 9], tag="q"))
    print(k(2))
print(type(make(B, 1))(10))


def bad(c: type[A]) -> None:
    try:
        print(c())
    except TypeError as e:
        print("TypeError")


bad(A)
bad(B)


class D(A):
    def __init__(self) -> None:
        super().__init__(99)


def one(c: type[A]) -> None:
    try:
        print(c(1))
    except TypeError:
        print("TypeError one")


one(D)
bad(D)


def plain(c: type[Plain]) -> Plain:
    return c()


print(type(plain(Plain)) is Plain)


def fail(c: type[Exception]) -> None:
    try:
        raise c("boom", 2)
    except Exception as e:
        print(type(e), e, e.args, repr(e))
    try:
        raise c
    except Exception as e:
        print(type(e), e, e.args)


fail(Err)
fail(ValueError)
fail(KeyError)


def fail2(c: type[Err2]) -> None:
    try:
        raise c(4) from c(5)
    except Err2 as e:
        print(e.number, e.args, e.__cause__)


fail2(Err2)


def apply(f: Callable[[int], A], n: int) -> A:
    return f(n)


print(apply(A, 1), apply(B, 2), apply(C, 3))
print(list(map(A, [1, 2])), [x.n for x in map(B, [1, 2])])
fs: list[Callable[[int], object]] = [A, str, abs, lambda n: n + 1, float]
print([f(5) for f in fs])
print(fs[0] is A, fs[1] == str, A in fs)
ks: dict[str, type] = {"a": A, "i": int}
print(ks)
print(sorted([3, 1, 2], key=str), sorted(["b", "a"], key=lambda s: s))


class Num:
    def __init__(self, v: int) -> None:
        self.v = v

    def __int__(self) -> int:
        return self.v

    def __float__(self) -> float:
        return self.v / 2

    def __index__(self) -> int:
        return self.v + 1


def conv(c: type[int], d: type[float], n: Num) -> None:
    print(c(n), d(n), c("7"), c(True), c("ff", 16), c())


conv(int, float, Num(7))


def flag(c: type[int]) -> None:
    print(c(1))


flag(bool)
flag(int)
