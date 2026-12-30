from collections.abc import Callable


class Shape:
    def __init__(self, n: int) -> None:
        self.n = n

    def area(self, k: int) -> int:
        return self.n * k


class Square(Shape):
    def area(self, k: int) -> int:
        return self.n * self.n * k


class Quiet:
    def __call__(self, k: int) -> int:
        return k * 2

    def __bool__(self) -> bool:
        print("bool")
        return False


def triple(k: int) -> int:
    return k * 3


def pick(f: Callable[[int], int] | None, s: Shape) -> int:
    g = f or s.area
    return g(5)


def pick_class(c: type[Shape] | None) -> int:
    k = c or Square
    return k(3).area(1)


def pick_object(d: Quiet | None) -> int:
    g: Callable[[int], int] = d or triple
    return g(4)


def pick_builtin(f: Callable[[int], None] | None, xs: list[int]) -> None:
    g = f or xs.append
    g(7)
    print(xs)


print(pick(None, Square(2)), pick(triple, Shape(2)), pick(Quiet(), Shape(2)))
print(pick_class(None), pick_class(Shape))
print(pick_object(None), pick_object(Quiet()))
pick_builtin(None, [1])

handlers = {"a": Shape(1).area}
h = handlers.get("a") and handlers["a"]
print(h(3) if h else None)


class Doubler:
    def __call__(self, k: int, plus: int = 0) -> int:
        return k * 2 + plus


class Box:
    def __init__(self, k: int, plus: int = 0) -> None:
        self.k = k + plus

    def __repr__(self) -> str:
        return f"Box({self.k})"


def thrice(k: int, plus: int = 0) -> int:
    return k * 3 + plus


def maybe(flag: bool) -> int:
    f = Doubler() if flag else thrice
    print(f(1), f(1, plus=2), sorted([3, 1, 2], key=f), list(map(f, [1, 2])))
    print(max([1, 2], key=f), [f(x) for x in [1, 2]])
    return f(2)


def make(flag: bool) -> None:
    f = Box if flag else thrice
    print(f(1), f(1, plus=2), list(map(f, [1, 2])))


def fallback(key: Callable[[int], int] | None) -> list[int]:
    return sorted([3, 1, 2], key=key or Doubler())


print(maybe(True), maybe(False))
make(True)
make(False)
print(fallback(None), fallback(lambda k: -k))
chosen = Doubler() if fallback(None) else thrice
print(chosen(9))
