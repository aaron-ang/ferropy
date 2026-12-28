class Rank:
    def __init__(self, value: int) -> None:
        self.value = value

    def __lt__(self, other: "Rank") -> bool:
        return self.value < other.value

    def __le__(self, other: "Rank") -> bool:
        return self.value <= other.value

    def __gt__(self, other: "Rank") -> bool:
        return self.value > other.value

    def __ge__(self, other: "Rank") -> bool:
        return self.value >= other.value


a, b = Rank(1), Rank(2)
print(a < b, a <= b, a > b, a >= b, a < a, a <= a, b > a, b >= b)


class Measure:
    def __init__(self, value: int) -> None:
        self.value = value

    def __lt__(self, other: "Measure") -> bool:
        print("lt", self.value, other.value)
        return True

    def __gt__(self, other: "Measure") -> bool:
        print("gt", self.value, other.value)
        return False


class Heavier(Measure):
    pass


class Lighter(Measure):
    def __gt__(self, other: "Measure") -> bool:
        print("own gt", self.value, other.value)
        return True


print(Measure(1) < Measure(2), Measure(1) > Measure(2))
print(Measure(1) < Heavier(2), Heavier(1) > Measure(2))
print(Measure(1) > Heavier(2), Heavier(1) < Measure(2))
print(Measure(1) < Lighter(2), Lighter(1) > Measure(2))
print(Lighter(1) < Measure(2), Measure(1) > Lighter(2))


class Shy:
    def __lt__(self, other: "Shy") -> bool:
        return NotImplemented

    def __gt__(self, other: object) -> bool:
        return NotImplemented


class Calm:
    def __lt__(self, other: "Shy") -> bool:
        return True


print(Calm() < Shy(), Shy() > Calm())


class Plain:
    pass


class Unequal:
    def __ne__(self, other: object) -> bool:
        return True


class Equal:
    def __eq__(self, other: object) -> bool:
        return True


class Both:
    def __eq__(self, other: object) -> bool:
        return True

    def __ne__(self, other: object) -> bool:
        return False


p = Plain()
print(p != p, p != Plain(), Unequal() != Unequal(), Equal() != Equal())
print(Both() != Both(), Both() == Both(), Equal() == Equal())


class Base:
    def __init__(self, value: int) -> None:
        self.value = value

    def __lt__(self, other: "Base") -> bool:
        return self.value < other.value


class Child(Base):
    def __lt__(self, other: "Base") -> bool:
        return super().__lt__(other) and True


class Inherits(Base):
    pass


print(Child(1) < Base(2), Base(1) < Child(2), Inherits(3) < Base(1))


def pick(label: str, value: int) -> Rank:
    print("evaluate", label)
    return Rank(value)


print(pick("x", 1) < pick("y", 2) < pick("z", 3))
print(pick("x", 3) < pick("y", 2) < pick("z", 1))
print(pick("x", 1) <= pick("y", 1) >= pick("z", 0))


class Note(Exception):
    def __ge__(self, other: "Note") -> bool:
        print("note ge")
        return True


print(Note() >= Note())
