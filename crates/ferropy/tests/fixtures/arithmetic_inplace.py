class Box:
    def __init__(self, value: int) -> None:
        self.value = value

    def __iadd__(self, other: int) -> "Box":
        self.value += other
        return self

    def __isub__(self, other: int) -> "Box":
        self.value -= other
        return self

    def __imul__(self, other: int) -> "Box":
        self.value *= other
        return self

    def __ifloordiv__(self, other: int) -> "Box":
        self.value //= other
        return self

    def __imod__(self, other: int) -> "Box":
        self.value %= other
        return self

    def __ilshift__(self, other: int) -> "Box":
        self.value <<= other
        return self

    def __irshift__(self, other: int) -> "Box":
        self.value >>= other
        return self

    def __iand__(self, other: int) -> "Box":
        self.value &= other
        return self

    def __ixor__(self, other: int) -> "Box":
        self.value ^= other
        return self

    def __ior__(self, other: int) -> "Box":
        self.value |= other
        return self


b = Box(1)
alias = b
b += 2
b -= 1
b *= 5
b //= 2
b %= 7
b <<= 2
b >>= 1
b &= 6
b ^= 3
b |= 8
print(b.value, alias.value, alias is b)


class Holder:
    def __init__(self) -> None:
        self.box = Box(1)
        self.boxes = [Box(10), Box(20)]


holder = Holder()
holder.box += 4
holder.boxes[1] -= 5
table = {"a": Box(3)}
table["a"] *= 2
print(holder.box.value, holder.boxes[1].value, table["a"].value)


class Plain:
    def __init__(self, value: int) -> None:
        self.value = value

    def __add__(self, other: int) -> "Plain":
        return Plain(self.value + other)


plain = Plain(1)
kept = plain
plain += 5
print(plain.value, kept.value)


class Shy:
    def __init__(self, value: int) -> None:
        self.value = value

    def __iadd__(self, other: int) -> "Shy":
        return NotImplemented

    def __add__(self, other: int) -> "Shy":
        return Shy(self.value + other * 100)


shy = Shy(1)
shy += 2
print(shy.value)


class Right:
    def __radd__(self, other: int) -> int:
        return other * 10


number = 3
number += Right()
print(number)


class Tally:
    def __init__(self) -> None:
        self.total = 0

    def __iadd__(self, other: int) -> "Tally":
        self.total = self.total + other
        return self


tally = Tally()
tally += 4
tally += 6
print(tally.total)


class Base:
    def __init__(self, n: int) -> None:
        self.n = n

    def __imul__(self, other: int) -> "Wide":
        return Wide(self.n * other)


class Wide(Base):
    pass


class Owner:
    def __init__(self) -> None:
        self.part = Base(3)


def part(owner: Owner) -> Base:
    return owner.part


def grow() -> None:
    owner = Owner()
    owner.part *= 2
    print(part(owner).n, isinstance(part(owner), Wide))
    loop = Base(1)
    for _ in range(3):
        loop *= 2
    print(loop.n, isinstance(loop, Wide))
    cell = Base(1)
    cell *= 4

    def show() -> None:
        print(cell.n, isinstance(cell, Wide))

    show()


grow()
