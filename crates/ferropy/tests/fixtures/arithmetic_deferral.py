class Base:
    def __add__(self, other: "Base") -> "Base":
        print("base")
        return self


class Child(Base):
    def __add__(self, other: "Base") -> "Base":
        print("child")
        return super().__add__(other)


class Mixin(Base):
    def __add__(self, other: "Base") -> "Base":
        print("mixin")
        return NotImplemented


class Both(Child, Mixin):
    pass


class Right(Base):
    def __radd__(self, other: "Base") -> "Base":
        print("radd")
        return self


def add(a: Base, b: Base) -> None:
    try:
        print((a + b) is None)
    except TypeError:
        print("TypeError")


class Optional:
    def __add__(self, other: int) -> int | None:
        return None if other > 5 else other

    def __radd__(self, other: int) -> int | str:
        return "r" if other > 5 else other

    def __sub__(self, other: int | None) -> int:
        return 5 if other is None else other + 1


class Inherits(Optional):
    def __add__(self, other: int) -> int | None:
        return super().__add__(other)


class Empty:
    def __add__(self, other: "Empty") -> None:
        print("empty")


class Fills(Empty):
    def __add__(self, other: "Empty") -> None:
        return super().__add__(other)


def results(a: Optional) -> None:
    print(a + 1, a + 9, 1 + a, 9 + a)
    print(a - True, a - 3, a - None)


def main() -> None:
    add(Child(), Base())
    add(Both(), Base())
    add(Both(), Right())
    results(Optional())
    results(Inherits())
    print(Fills() + Fills())


main()
