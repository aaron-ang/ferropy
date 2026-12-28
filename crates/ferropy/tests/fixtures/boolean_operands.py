class Box:
    def __init__(self, n: int) -> None:
        self.n = n

    def __bool__(self) -> bool:
        print("bool", self.n)
        return self.n > 0


def say(n: int) -> int:
    print("say", n)
    return n


def text(name: str | None) -> str:
    return name or "none"


def size(xs: list[int] | None) -> int:
    return len(xs or [1, 2])


def both(name: str | None, n: int) -> int | str | None:
    return name and n


def three(a: int, b: int, c: int) -> int:
    return say(a) or say(b) or say(c)


def mixed(a: int, flag: bool) -> int:
    return a or flag


def aliased(items: list[int]) -> int:
    other = items
    x = items[0] or other[1]
    return x


def drop(items: list[int]) -> list[int]:
    return items and items[1:]


def named(n: int) -> int:
    return (m := n) and m + 1


for name in (None, "", "x"):
    print(text(name), both(name, 3))
print(size(None), size([]), size([1]))
print(three(0, 0, 0), three(0, 2, 3), three(1, 2, 3))
print(mixed(0, True), mixed(0, False), mixed(4, True))
print(aliased([0, 5]), aliased([True, 5]), aliased([0, False]))
print(drop([]), drop([1, 2]))
print(named(0), named(4))
print((Box(0) or Box(2)).n, (Box(0) and Box(2)).n, (Box(1) or Box(2)).n)


class Token:
    def __init__(self, n: int) -> None:
        self.n = n

    def __bool__(self) -> bool:
        return self.n > 0

    def __del__(self) -> None:
        print("del", self.n)


def token(n: int) -> Token:
    print("token", n)
    return Token(n)


def released(n: int) -> None:
    if n == 0:
        a = token(0) or token(-1) or token(1)
        print("a", a.n)
    elif n == 1:
        b = token(2) and token(3) and token(4)
        print("b", b.n)
    else:
        c = token(5) and token(-2) and token(6)
        print("c", c.n)


for n in range(3):
    released(n)
