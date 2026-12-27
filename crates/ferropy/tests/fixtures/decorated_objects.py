from collections.abc import Callable


class P:
    def __init__(self, n: int) -> None:
        self.n = n

    def __repr__(self) -> str:
        return f"P({self.n})"

    def __eq__(self, other: object) -> bool:
        print("eq", self.n)
        return isinstance(other, P) and other.n == self.n

    def __hash__(self) -> int:
        print("hash", self.n)
        return self.n


def log(f: Callable[[object], str]) -> Callable[[object], str]:
    def w(x: object) -> str:
        print("call", x)
        return f(x) + "."

    return w


def memo(f: Callable[[P], P]) -> Callable[[P], P]:
    seen: dict[P, P] = {}

    def w(p: P) -> P:
        if p not in seen:
            seen[p] = f(p)
        return seen[p]

    return w


def always(f: Callable[[object, object], bool]) -> Callable[[object, object], bool]:
    return f


@log
def text(x: object) -> str:
    return str(x)


@memo
def nxt(p: P) -> P:
    return P(p.n + 1)


@always
def same(a: object, b: object) -> bool:
    return a == b


print(text(P(1)), text(None), text([P(2)]))
print(nxt(P(1)), nxt(P(1)))
print(same(P(1), P(1)), same(1, P(1)), same("a", "a"))


def const(f: Callable[[], int]) -> P:
    return P(f())


@const
def val() -> int:
    return 9


print(val, val == P(9), {val: 1}[P(9)], f"{val}")
