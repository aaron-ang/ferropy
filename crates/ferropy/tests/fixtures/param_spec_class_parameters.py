from collections.abc import Callable
from typing import Concatenate


class Registry[**P, R]:
    def __init__(self) -> None:
        self.items: dict[str, Callable[P, R]] = {}
        self.hooks: list[Callable[P, None]] = []

    def add(self, name: str, f: Callable[P, R]) -> Callable[P, R]:
        self.items[name] = f
        return f

    def hook(self, f: Callable[P, None]) -> None:
        self.hooks.append(f)

    def call(self, name: str, *args: P.args, **kwargs: P.kwargs) -> R:
        for h in self.hooks:
            h(*args, **kwargs)
        return self.items[name](*args, **kwargs)


class Bound[T, **P, R]:
    def __init__(self, obj: T, f: Callable[Concatenate[T, P], R]) -> None:
        self.obj = obj
        self.f = f

    def call(self, *args: P.args, **kwargs: P.kwargs) -> R:
        return self.f(self.obj, *args, **kwargs)


def show(a: int, b: int) -> None:
    print("show", a, b)


r: Registry[[int, int], int] = Registry()
r.add("add", lambda a, b: a + b)
r.add("mul", lambda a, b: a * b)
r.hook(show)
print(r.call("add", 2, 3) + 1, r.call("mul", 4, 5))
try:
    r.call("none", 1, 2)
except KeyError as e:
    print("KeyError", e)


def rep(s: str, n: int, sep: str = "-") -> str:
    return s * n + sep


b = Bound("ab", rep)
print(b.call(2), b.call(n=3, sep="+"), b.call(1, sep="q"))


class One[**P]:
    def __init__(self, f: Callable[P, int]) -> None:
        self.f = f

    def go(self, *args: P.args, **kwargs: P.kwargs) -> int:
        return self.f(*args, **kwargs)


def triple(x: int, y: int, z: int) -> int:
    return x * 100 + y * 10 + z


o: One[int, int, int] = One(triple)
print(o.go(1, 2, 3))
x: One[...] = o
print(x.go(3, 2, 1))
try:
    x.go(1)
except TypeError as e:
    print("TypeError")
