import traceback
from types import CellType
from typing import cast


class Counter:
    """Counts what it is told to."""

    step = 1

    def __init__(self, start: int) -> None:
        self.count = start
        self.history = [start]

    def add(self, n: int) -> int:
        self.count += n * self.step
        self.history.append(self.count)
        return self.count

    def twice(self, n: int) -> int:
        self.add(n)
        return self.add(n)

    def ratio(self, d: int) -> float:
        return self.count / d

    def describe(self) -> str:
        return f"Counter({self.count}, {len(self.history)})"

    # An instance attribute hides the class attribute.
    def boost(self) -> None:
        self.step = 10


# A subclass that overrides a method and calls the one it overrides.
class Doubling(Counter):
    step = 2

    def add(self, n: int) -> int:
        return Counter.add(self, n) + 0

    def __repr__(self) -> str:
        return self.describe()


# Private names run from source.
class Hidden:
    def __init__(self) -> None:
        self.__secret = 1

    def reveal(self) -> int:
        return self.__secret


# `super()` and `__class__` run natively.
class Child(Counter):
    def __init__(self) -> None:
        super().__init__(10)

    def add(self, n: int) -> int:
        return super(Child, self).add(n) + super().add(n)

    def name(self) -> str:
        return __class__.__name__ + "/" + type(self).__name__

    @classmethod
    def make(cls) -> "Child":
        return cls()

    def missing(self) -> None:
        super().boost()


class Grandchild(Child):
    pass


# A builtin method decorator runs natively.
class Tools:
    @staticmethod
    def double(x: int) -> int:
        return 2 * x

    @classmethod
    def make(cls) -> "Tools":
        return cls()

    # Before the class exists, its cell is empty. A first parameter named
    # `self` would make the traceback suggest `self.__class__` from the
    # frame's locals, which a native frame does not have.
    def early(this: object) -> type:
        return __class__

    def early_super(this: "Tools") -> object:
        return super().__init__

    try:
        early(None)
    except NameError:
        traceback.print_exc()
    try:
        early_super(cast("Tools", None))
    except NameError:
        traceback.print_exc()


# A cell that holds no class makes `super()` fail.
class Odd(Counter):
    def bump(self) -> int:
        return super().add(1)


def main() -> None:
    c = Counter(1)
    print(c.twice(3), c.describe(), Counter.add(c, 1))
    d = Doubling(0)
    print(d.twice(2), repr(d), d.step, type(d).__name__)
    print(Hidden().reveal(), Child().count, Tools.double(4), type(Tools.make()).__name__)
    g = Grandchild.make()
    print(g.add(1), g.name(), type(Child.make()).__name__, Tools().early().__name__)
    c.boost()
    print(c.add(1), Counter.step)
    total = 0
    for i in range(1000):
        total += Counter(i).add(i)
    print(total)
    try:
        c.ratio(0)
    except ZeroDivisionError:
        traceback.print_exc()


# Native code looks methods up on the live class.
def finish() -> None:
    d = Doubling(0)
    print(Counter(1).add(5), d.add(5))
    try:
        Grandchild().missing()
    except AttributeError:
        traceback.print_exc()
    d.ratio(0)


main()
cast(tuple[CellType], Odd.bump.__closure__)[0].cell_contents = 5
try:
    Odd(0).bump()
except RuntimeError:
    traceback.print_exc()
Counter.add = lambda self, n: -n
del Counter.boost
finish()
