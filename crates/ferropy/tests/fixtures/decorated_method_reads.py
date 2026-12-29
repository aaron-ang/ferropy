from typing import Callable, TypeVar

T = TypeVar("T")


def twice(f: Callable[[T, int], int]) -> Callable[[T, int], int]:
    return lambda self, n: f(self, n) * 2


def same(f: Callable[[T, int], int]) -> Callable[[T, int], int]:
    print("decorate")
    return f


class Constant:
    def __init__(self, n: int) -> None:
        self.n = n

    def __call__(self, m: int) -> int:
        return self.n + m


def constant(f: Callable[[T, int], int]) -> Callable[..., int]:
    return Constant(100)


def each(f: Callable[[int], int], count: int) -> list[int]:
    return [f(i) for i in range(count)]


class A:
    k = 1

    @twice
    def m(self, n: int) -> int:
        return n + self.k

    @same
    def p(self, n: int) -> int:
        return n - self.k

    def plain(self, n: int) -> int:
        return n

    @constant
    def replaced(self, n: int) -> int:
        return n

    def bound(self) -> Callable[[int], int]:
        return self.m


class B(A):
    k = 7

    def m(self, n: int) -> int:
        return -n

    @twice
    def plain(self, n: int) -> int:
        return n + 1


a = A()
read = a.m
print(read(3), a.bound()(4))
unbound = A.m
print(unbound(a, 4))
b: A = B()
for item in (a, b):
    held = [item.m, item.p, item.plain, item.replaced]
    print([f(10) for f in held])
    print(each(item.m, 3), list(map(item.plain, [1, 2])))
print(a.p == a.p, a.p == b.p, A.p == A.p)

F = TypeVar("F")


def kept(function: F) -> F:
    return function


class C:
    @kept
    def plain(self, a: int, b: int = 1) -> int:
        return a + b

    @kept
    def key(self, a: int) -> int:
        return -a


c = C()
plain = c.plain
print(plain(1), plain(1, b=5), plain(b=2, a=3))
through = C.plain
print(through(c, 2), through(c, b=3, a=4))
print(sorted([1, 3, 2], key=c.key), list(map(c.plain, [1, 2])), each(c.plain, 2))
