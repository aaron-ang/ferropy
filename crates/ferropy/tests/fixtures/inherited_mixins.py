class Base:
    kind = "base"

    def __init__(self) -> None:
        self.log: list[str] = []
        self.log.append("Base")

    def name(self) -> str:
        return "base"


class Left(Base):
    def __init__(self) -> None:
        super().__init__()
        self.log.append("Left")
        self.left = 1

    def name(self) -> str:
        return "left>" + super().name()


class Right(Base):
    kind = "right"

    def __init__(self) -> None:
        super().__init__()
        self.log.append("Right")
        self.right = 2

    def name(self) -> str:
        return "right>" + super().name()

    def only(self) -> int:
        return self.right


class Both(Left, Right):
    def name(self) -> str:
        return "both>" + super().name()


class Swapped(Right, Left):
    pass


def left(o: Left) -> str:
    return o.name() + o.kind


def right(o: Right) -> str:
    return o.name() + o.kind + str(o.right)


b = Both()
print(b.log, b.name(), b.left, b.right, b.only(), b.kind)
s = Swapped()
print(s.log, s.name(), s.kind)
for l in [Left(), b, s]:
    print(left(l))
for r in [Right(), b, s]:
    print(right(r), isinstance(r, Left), isinstance(r, Base))


def narrow(o: Right) -> int:
    if isinstance(o, Both):
        return o.left + o.right
    return 0


print(narrow(b), narrow(s))


class Mixin:
    count = 0

    def bump(self) -> int:
        self.count += 1
        return self.count


class Named:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("bye", self.name)


class Counter(Mixin, Named):
    pass


class Other(Named, Mixin):
    pass


c = Counter("c")
print(c.bump(), c.bump(), c.name, Counter.count, isinstance(c, Mixin))
del c
def pick(flag: bool) -> None:
    x = Counter("x") if flag else Other("y")
    take(x)
    show(x)
def show(n: Named) -> None:
    print(n.name)
def take(m: Mixin) -> None:
    print(m.bump())
pick(True)
pick(False)
print(Both.kind, Swapped.kind)


class Measured:
    __slots__ = ()
    size: float

    def half(self) -> float:
        return self.size / 2


class Item:
    def __init__(self) -> None:
        self.size = 3


class Box(Measured, Item):
    def __init__(self) -> None:
        super().__init__()
        print(self.half())
        self.size = 4


print(Box().half())


class Counts:
    __slots__ = ()
    count: int

    def next(self) -> int:
        return self.count + 1


class Start:
    __slots__ = ("count",)

    def __init__(self) -> None:
        self.count = 1


class Tally(Counts, Start):
    __slots__ = ()


print(Tally().next())
