class Base:
    def __init__(self, a: int) -> None:
        self.a = a

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Base) and self.a == other.a

    def __hash__(self) -> int:
        return hash(self.a)


class Point(Base):
    def __init__(self, a: int, b: int) -> None:
        super().__init__(a)
        self.b = b

    def __eq__(self, other: object) -> bool:
        if not super().__eq__(other):
            return False
        return isinstance(other, Point) and self.b == other.b

    def __hash__(self) -> int:
        return super().__hash__() * 31 + hash(self.b)


class Named(Base):
    pass


class Loose(Base):
    def __eq__(self, other: object) -> bool:
        return True


class Big(Base):
    def __hash__(self) -> int:
        return 10**40 + self.a


class Flag(Base):
    def __hash__(self) -> int:
        return True


class Bad(Base):
    def __hash__(self) -> int:
        raise ValueError("no hash")


class Plain:
    pass


items: list[Base] = [Base(1), Point(1, 2), Named(1), Loose(3), Big(1)]
for x in items:
    print([x == y for y in items], [x != y for y in items])
print(Point(1, 2) == Point(1, 2), hash(Point(1, 2)) == hash(Point(1, 2)), len({Point(1, 2), Point(1, 2), Point(1, 3)}))
print(Named(1) in {Base(1)}, hash(Flag(1)), hash(Big(2)) == hash(10**40 + 2))
for bad in (Loose(1), Bad(1)):
    try:
        print({bad})
    except (TypeError, ValueError) as e:
        print("no")
    try:
        print({bad: 1})
    except (TypeError, ValueError) as e:
        print("no")
    try:
        print(bad in {1: 2}, len({1: 2}))
    except (TypeError, ValueError) as e:
        print("no")
    try:
        print(hash((1, bad)))
    except (TypeError, ValueError) as e:
        print("no")
    try:
        print(bad in {1})
    except (TypeError, ValueError) as e:
        print("no")
p = Plain()
print(p == p, p == Plain(), len({p, p, Plain()}), p in [p], hash(p) == hash(p))


def same(x: Base, y: Base) -> bool:
    return x == y


print(same(Base(1), Named(1)), same(Named(1), Point(1, 1)))


class Str:
    def __init__(self, s: str) -> None:
        self.s = s

    def __eq__(self, other: object) -> bool:
        if isinstance(other, str):
            return self.s == other
        if isinstance(other, Str):
            return self.s == other.s
        return NotImplemented

    def __hash__(self) -> int:
        return hash(self.s)


d: dict[str | Str, int] = {"a": 1}
d[Str("a")] = 2
d[Str("b")] = 3
print(len(d), d["a"], d["b"], "b" in d, {"a", "b"} == {Str("a"), Str("b")}, Str("a") in {"a"})
print((Str("a"), 1) in {("a", 1)}, frozenset({Str("a")}) == frozenset({"a"}), ["a"] == [Str("a")], "a" == Str("a"))
print(Str("x") == 1, Str("x") != 1, 1 == Str("x"))
