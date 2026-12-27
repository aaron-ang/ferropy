class D:
    def __init__(self) -> None:
        print("D")
        self.v = 0

    def step(self, n: int) -> int:
        return n

    @property
    def tag(self) -> str:
        return "D"

    @classmethod
    def name(cls) -> str:
        return "D"


class E(D):
    def __init__(self) -> None:
        print("E")
        super().__init__()
        self.v += 1

    def step(self, n: int) -> int:
        return super().step(n) * 2

    @property
    def tag(self) -> str:
        return "E" + super().tag

    @classmethod
    def name(cls) -> str:
        return "E" + super().name()


class F(D):
    def __init__(self) -> None:
        print("F")
        super().__init__()
        self.v += 10

    def step(self, n: int) -> int:
        return super().step(n) + 3

    @property
    def tag(self) -> str:
        return "F" + super().tag

    @classmethod
    def name(cls) -> str:
        return "F" + super().name()


class G(E, F):
    def step(self, n: int) -> int:
        return super().step(n) - 1


class H(F):
    pass


class I(E, H):
    pass


class J(G, I):
    pass


for d in [D(), E(), F(), G(), H(), I(), J()]:
    print(d.step(5), d.tag, d.name(), d.v)
print(G.name(), J.name(), I.name(), E.name())
f: F = J()
e: E = J()
print(f.step(1), e.step(1), f == e, f is f, F.step(f, 2), E.step(e, 2))
print(isinstance(f, E), isinstance(f, H), isinstance(e, G))
def cond(x: D) -> int:
    if isinstance(x, G):
        return 1
    if isinstance(x, (E, F)):
        return 2
    return 3
print([cond(x) for x in [D(), E(), F(), G(), H(), I(), J()]])
