from collections.abc import Iterator

from show import show


# Every method prints its call, then gives a value, returns `NotImplemented` or
# raises, as the character of its kind in `modes` says.
class Operand:
    def __init__(self, name: str, modes: str) -> None:
        self.name = name
        self.modes = modes

    def answers(self, kind: int, other: object) -> bool:
        shown = other.name if isinstance(other, Operand) else repr(other)
        print(" ", self.name, ("in place", "forward", "reflected")[kind], shown)
        if self.modes[kind] == "r":
            raise ValueError(self.name)
        return self.modes[kind] == "v"


class Left(Operand):
    def __repr__(self) -> str:
        return f"{self.name} {self.modes}"

    def __add__(self, other: object) -> "Left":
        if self.answers(1, other):
            return Left("sum", "ddd")
        return NotImplemented

    def __mul__(self, other: object) -> "Left":
        if self.answers(1, other):
            return Left("product", "ddd")
        return NotImplemented

    def __lt__(self, other: object) -> bool:
        if self.answers(1, other):
            return True
        return NotImplemented


class Updated(Left):
    def __iadd__(self, other: object) -> Left:
        if self.answers(0, other):
            return self
        return NotImplemented

    def __imul__(self, other: object) -> Left:
        if self.answers(0, other):
            return self
        return NotImplemented


# The subclasses of `Left` have the same method, override it or add it.
class Both(Left):
    def __radd__(self, other: object) -> Left:
        if self.answers(2, other):
            return Left("reflected sum", "ddd")
        return NotImplemented

    def __rmul__(self, other: object) -> Left:
        if self.answers(2, other):
            return Left("reflected product", "ddd")
        return NotImplemented

    def __gt__(self, other: object) -> bool:
        if self.answers(2, other):
            return False
        return NotImplemented


class Inherits(Both):
    pass


class Overrides(Both):
    def __radd__(self, other: object) -> Left:
        if self.answers(2, other):
            return Left("overriding sum", "ddd")
        return NotImplemented

    def __gt__(self, other: object) -> bool:
        if self.answers(2, other):
            return False
        return NotImplemented


class Unrelated(Operand):
    def __radd__(self, other: object) -> Left:
        if self.answers(2, other):
            return Left("unrelated sum", "ddd")
        return NotImplemented

    def __rmul__(self, other: object) -> Left:
        if self.answers(2, other):
            return Left("unrelated product", "ddd")
        return NotImplemented

    def __gt__(self, other: object) -> bool:
        if self.answers(2, other):
            return False
        return NotImplemented


def add(left: Left, right: Left | Unrelated) -> object:
    return left + right


def multiply(left: Left, right: Left | Unrelated) -> object:
    return left * right


def less(left: Left, right: Left | Unrelated) -> object:
    return left < right


def add_one(left: Left) -> object:
    return left + 1


def multiply_by_one(left: Left) -> object:
    return left * 1


def less_than_one(left: Left) -> object:
    return left < 1


def add_to_one(right: Both | Unrelated) -> object:
    return 1 + right


def multiply_one(right: Both | Unrelated) -> object:
    return 1 * right


def one_less(right: Both | Unrelated) -> object:
    return 1 < right


def add_in_place(left: Left, right: Left | Unrelated) -> tuple[Left, bool]:
    target = left
    target += right
    return target, target is left


def multiply_in_place(left: Left, right: Left | Unrelated) -> tuple[Left, bool]:
    target = left
    target *= right
    return target, target is left


def add_one_in_place(left: Left) -> tuple[Left, bool]:
    target = left
    target += 1
    return target, target is left


def multiply_by_one_in_place(left: Left) -> tuple[Left, bool]:
    target = left
    target *= 1
    return target, target is left


def objects(left: Left, right: Left | Unrelated) -> None:
    print(left.name, left.modes, right.name, right.modes)
    print("+", show(add, left, right))
    print("*", show(multiply, left, right))
    print("<", show(less, left, right))
    print("+=", show(add_in_place, left, right))
    print("*=", show(multiply_in_place, left, right))


def built_in(left: Left, right: Both | Unrelated) -> None:
    print(left.name, left.modes, 1, right.name, right.modes)
    print("+", show(add_one, left), show(add_to_one, right))
    print("*", show(multiply_by_one, left), show(multiply_one, right))
    print("<", show(less_than_one, left), show(one_less, right))
    print("+=", show(add_one_in_place, left))
    print("*=", show(multiply_by_one_in_place, left))


# An object that a list can extend itself with or be repeated by, after the
# reflected method, and that a dict takes before it.
class Items(Operand):
    def __iter__(self) -> Iterator[int]:
        print(" ", self.name, "iter")
        if self.modes[0] == "r":
            raise ValueError("iter")
        return iter([7, 8])

    def __index__(self) -> int:
        print(" ", self.name, "index")
        if self.modes[0] == "r":
            raise ValueError("index")
        return 2


class Reflected(Items):
    def __radd__(self, other: object) -> list[int]:
        if self.answers(2, other):
            return [0]
        return NotImplemented

    def __rmul__(self, other: object) -> list[int]:
        if self.answers(2, other):
            return [0]
        return NotImplemented


class Pairs(Operand):
    def __iter__(self) -> Iterator[tuple[int, int]]:
        print(" ", self.name, "iter")
        if self.modes[0] == "r":
            raise ValueError("iter")
        return iter([(1, 2), (3, 4)])

    def __ror__(self, other: object) -> dict[int, int]:
        if self.answers(2, other):
            return {}
        return NotImplemented


def extend(right: Items) -> tuple[list[int], list[int]]:
    items = [1]
    alias = items
    items += right
    return items, alias


def repeat(right: Items) -> tuple[list[int], list[int]]:
    items = [1]
    alias = items
    items *= right
    return items, alias


def repeated(right: Items) -> object:
    return [1] * right


def update(right: Pairs) -> tuple[dict[int, int], dict[int, int]]:
    table = {1: 1}
    alias = table
    table |= right
    return table, alias


def lefts(modes: str) -> list[Left]:
    return [
        Left("left", modes),
        Updated("updated", modes),
        Both("both", modes),
        Inherits("inherits", modes),
        Overrides("overrides", modes),
    ]


for left in [left for a in "vdr" for b in "vdr" for c in "vdr" for left in lefts(a + b + c)]:
    for mode in "vdr":
        modes = "dd" + mode
        unrelated = Unrelated("unrelated", modes)
        objects(left, unrelated)
        for right in (
            Left("left", modes),
            Both("both", modes),
            Inherits("inherits", modes),
            Overrides("overrides", modes),
        ):
            objects(left, right)
        built_in(left, unrelated)

for modes in [first + "d" + last for first in "vr" for last in "vdr"]:
    for items in (Items("items", modes), Reflected("reflected", modes)):
        print(items.name, modes)
        print("+=", show(extend, items))
        print("*=", show(repeat, items))
        print("*", show(repeated, items))
    print("|=", show(update, Pairs("pairs", modes)))
