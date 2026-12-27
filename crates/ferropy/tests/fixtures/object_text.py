class P:
    def __init__(self, x: int) -> None:
        self.x = x

    def __repr__(self) -> str:
        return f"P({self.x})"


class Q(P):
    def __str__(self) -> str:
        return "Q:" + super().__str__() + "|" + super().__repr__()


class R(Q):
    def __repr__(self) -> str:
        return "R<" + super().__repr__() + ">"


class Plain:
    pass


class Sub(Plain):
    def __repr__(self) -> str:
        return "é"


def show(p: P) -> None:
    print(p, repr(p), str(p), f"{p} {p!r} {p!s} {p!a} {p:}")
    print(p.__str__(), p.__repr__(), P.__repr__(p), P.__str__(p))
    print([p], (p,), {"k": p}, {1: [p]})


show(P(1))
show(Q(2))
show(R(3))
o: P | None = Q(4)
print(o)
o = None
print(o)


def plain(p: Plain) -> str:
    return p.__str__() if isinstance(p, Sub) else "x"


print(plain(Plain()), plain(Sub()), f"{Sub()!a}")
q = Plain()
print(str(q) == repr(q), q.__repr__() == str(q), q.__str__() == str(q))
items: list[int | str | P] = [1, "a", Q(5)]
print(*items)
for i in items:
    print(i, f"{i!r}")
print(P(1), Q(2), sep=", ", end="!\n")
print({P(1)}, frozenset({Q(1)}))
print([str(p) for p in [P(1), P(2)]], sorted([P(3), P(1)], key=lambda p: str(p)))
