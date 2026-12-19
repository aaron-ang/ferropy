import traceback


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


# Private names and `super()` run from source.
class Hidden:
    def __init__(self) -> None:
        self.__secret = 1

    def reveal(self) -> int:
        return self.__secret


class Child(Counter):
    def __init__(self) -> None:
        super().__init__(10)


# A builtin method decorator runs natively.
class Tools:
    @staticmethod
    def double(x: int) -> int:
        return 2 * x

    @classmethod
    def make(cls) -> "Tools":
        return cls()


def main() -> None:
    c = Counter(1)
    print(c.twice(3), c.describe(), Counter.add(c, 1))
    d = Doubling(0)
    print(d.twice(2), repr(d), d.step, type(d).__name__)
    print(Hidden().reveal(), Child().count, Tools.double(4), type(Tools.make()).__name__)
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
    d.ratio(0)


main()
Counter.add = lambda self, n: -n
finish()
