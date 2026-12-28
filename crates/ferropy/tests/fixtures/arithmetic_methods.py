class Number:
    def __init__(self, value: int) -> None:
        self.value = value

    def __add__(self, other: int) -> int:
        return self.value + other

    def __radd__(self, other: int) -> int:
        return other * 100 + self.value

    def __sub__(self, other: "Number") -> int:
        return self.value - other.value

    def __mul__(self, other: int) -> "Number":
        return Number(self.value * other)

    def __rmul__(self, other: int) -> "Number":
        return Number(other * self.value + 1)

    def __truediv__(self, other: int) -> float:
        return self.value / other

    def __floordiv__(self, other: int) -> int:
        return self.value // other

    def __mod__(self, other: int) -> int:
        return self.value % other

    def __pow__(self, other: int) -> int:
        return self.value + other * 10

    def __matmul__(self, other: int) -> int:
        return self.value * 2 + other

    def __lshift__(self, other: int) -> int:
        return self.value << other

    def __rshift__(self, other: int) -> int:
        return self.value >> other

    def __and__(self, other: int) -> int:
        return self.value & other

    def __xor__(self, other: int) -> int:
        return self.value ^ other

    def __or__(self, other: int) -> int:
        return self.value | other


n = Number(7)
print(n + 1, n - Number(2), (n * 3).value, n / 2, n // 2, n % 4)
print(n ** 2, n @ 5, n << 2, n >> 1, n & 3, n ^ 5, n | 8)
print((2 * n).value, 100 + n, 2 + n)
print((n * True).value, True + n, (n * False).value)


class Parent:
    def __add__(self, other: "Parent") -> str:
        return "parent.__add__"

    def __radd__(self, other: "Parent") -> str:
        return "parent.__radd__"


class Child(Parent):
    def __radd__(self, other: "Parent") -> str:
        return "child.__radd__"


print(Parent() + Child(), Child() + Parent(), Parent() + Parent())


class Sink:
    def __add__(self, other: "Sink") -> str:
        return NotImplemented

    def __radd__(self, other: "Sink") -> str:
        return "sink.__radd__"


class Source(Sink):
    pass


print(Source() + Sink(), Sink() + Source())


class Counter:
    def __init__(self) -> None:
        self.count = 0

    def __add__(self, other: int) -> int:
        self.count = 99
        return self.count + other


def make(label: str, value: int) -> Counter:
    print(label)
    counter = Counter()
    counter.count = value
    return counter


c = Counter()
print(c + c.count, make("left", 1) + make("right", 2).count)


class Base:
    def __init__(self, x: int) -> None:
        self.x = x

    def __add__(self, other: int) -> int:
        return self.x + other


class Derived(Base):
    def __add__(self, other: int) -> int:
        return super().__add__(other) * 2


class Inherits(Base):
    pass


print(Derived(3) + 4, Base(3) + 4, Inherits(5) + 1)


class Reflected:
    def __init__(self, value: int) -> None:
        self.value = value

    def __radd__(self, other: int) -> int:
        return other + self.value

    def __rsub__(self, other: int) -> int:
        return other - self.value

    def __rmul__(self, other: int) -> int:
        return other * self.value

    def __rtruediv__(self, other: int) -> float:
        return other / self.value

    def __rfloordiv__(self, other: int) -> int:
        return other // self.value

    def __rmod__(self, other: int) -> int:
        return other % self.value

    def __rpow__(self, other: int) -> int:
        return other * other + self.value

    def __rmatmul__(self, other: int) -> int:
        return other * 10 + self.value

    def __rlshift__(self, other: int) -> int:
        return other << self.value

    def __rrshift__(self, other: int) -> int:
        return other >> self.value

    def __rand__(self, other: int) -> int:
        return other & self.value

    def __rxor__(self, other: int) -> int:
        return other ^ self.value

    def __ror__(self, other: int) -> int:
        return other | self.value


r = Reflected(3)
print(1 + r, 1 - r, 2 * r, 7 / r, 7 // r, 7 % r, 2 ** r, 2 @ r)
print(1 << r, 64 >> r, 6 & r, 6 ^ r, 6 | r)


class Scaled:
    def __mul__(self, factor: float) -> float:
        return factor * 2.5

    def __rmul__(self, factor: float) -> float:
        return factor * 0.5


print(Scaled() * 2, 2 * Scaled())


class Holder:
    def __radd__(self, other: list[int]) -> str:
        return "holder" if other[0] == 1 else "other"


print([1] + Holder(), [2] + Holder())


class Shy:
    def __add__(self, other: "Shy") -> str:
        return NotImplemented

    def __radd__(self, other: "Shy") -> str:
        return "shy reflected"


class ShyOverride(Shy):
    def __radd__(self, other: "Shy") -> str:
        return "override"


class ShyInherit(Shy):
    pass


def pair(a: Shy, b: Shy) -> str:
    return a + b


print(
    pair(Shy(), ShyInherit()),
    pair(ShyInherit(), Shy()),
    pair(Shy(), ShyOverride()),
    pair(ShyOverride(), Shy()),
    pair(ShyOverride(), ShyInherit()),
    pair(ShyInherit(), ShyOverride()),
)


class Flag:
    def __add__(self, other: int) -> int:
        return other

    def __radd__(self, other: int) -> int:
        return True


flag = Flag()
print(flag + True, True + flag, flag + 1)
through = flag + True
print(through, [flag + True, True + flag])
