class A:
    pass


class B:
    def __init__(self, n: int = 3) -> None:
        self.n = n


class Eq:
    def __eq__(self, k: object) -> bool:
        if k is A:
            print("built", isinstance(k(), A))
        return True

    def __hash__(self) -> int:
        return 1


class Many:
    def __contains__(self, k: type[B]) -> bool:
        return k().n == 3


class Maker:
    @classmethod
    def make(cls) -> "Maker":
        return cls()


print(A == Eq(), Eq() == A, A != Eq())
print(A in [Eq()], B in Many(), B not in Many())
print(type(Maker.make()) == Maker)
def plain() -> None:
    pass


def kind(x: object) -> type:
    return type(x)


print(kind(abs) is kind(plain), kind(abs) == kind(len), kind(plain) is kind(lambda: 1))
print(kind(abs), kind(plain))
names = {kind(plain): "function"}
print(names.get(kind(abs)), names.get(kind(kind)))
print(isinstance(abs, kind(plain)), isinstance(plain, kind(plain)), isinstance(len, kind(abs)))
