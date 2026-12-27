from collections.abc import Callable


class P:
    def __init__(self, n: int) -> None:
        self.n = n

    def __str__(self) -> str:
        return f"P{self.n}"

    def __eq__(self, other: object) -> bool:
        return isinstance(other, P) and other.n == self.n

    def __hash__(self) -> int:
        return hash(self.n)


type Pt = P
type Any2 = object
type Pts = list[Pt]
type Table = dict[Pt, Pts]
type Key[T] = dict[T, Pt]
Obj = object
Box = P
type Fn = Callable[[int], int]
type OrFn = int | Fn


def show(x: Any2) -> str:
    return str(x)


def show2(x: Obj) -> str:
    return f"{x}!"


def same(a: Any2, b: Any2) -> bool:
    return a == b


def find(xs: Pts, p: Pt) -> int:
    return xs.index(p)


def uniq(xs: Pts) -> int:
    return len({x for x in xs})


def tab(t: Table, k: Pt) -> Pts:
    return t[k]


def keyed(t: Key[str]) -> None:
    if t:
        for k, v in t.items():
            print(k, v, v == P(1), hash(v) == hash(P(1)))


print(
    show(P(1)),
    show2(P(2)),
    show(3),
    show2(None),
    same(P(1), P(1)),
    same(P(1), 1),
    same(1, P(1)),
)


def held(p: Box) -> Pt:
    return p


print(held(P(8)) == P(8), str(held(P(8))))
print(find([P(3), P(4)], P(4)), uniq([P(1), P(1), P(2)]))
print([str(x) for x in tab({P(1): [P(5)]}, P(1))])
keyed({"a": P(1), "b": P(2)})
print(P(1) == P(1), P(1) != P(2), {P(1)} == {P(1)}, P(1) in [P(1)], str(P(7)))


def nar(xs: Pts | None) -> int:
    if xs and xs[0] == P(1):
        return xs.count(P(1))
    return 0


print(nar([P(1), P(1)]), nar(None))


def m(x: Any2) -> str:
    match x:
        case P(n=1):
            return "one"
        case P():
            return "p"
        case int():
            return "i"
        case _:
            return "?"


print(m(P(1)), m(P(2)), m(3), m("s"))
