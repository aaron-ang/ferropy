from collections.abc import Iterator


class Items:
    def __iter__(self) -> Iterator[int]:
        print("iter")
        return iter([7, 8])


class Reflected(Items):
    def __radd__(self, other: list[int]) -> list[int]:
        print("radd", other)
        return [0]


class Deferring(Items):
    def __radd__(self, other: list[int]) -> list[int]:
        print("defer", other)
        return NotImplemented


class Sometimes(Items):
    def __init__(self, handles: bool) -> None:
        self.handles = handles

    def __radd__(self, other: object) -> list[int]:
        print("sometimes")
        if self.handles:
            return []
        return NotImplemented


class Failing(Items):
    def __radd__(self, other: list[int]) -> list[int]:
        raise ValueError("radd")


class Endless:
    def __iter__(self) -> Iterator[int]:
        raise KeyError("iter")

    def __radd__(self, other: list[int]) -> list[int]:
        return NotImplemented


class Count:
    def __index__(self) -> int:
        print("index")
        return 2

    def __rmul__(self, other: list[int]) -> list[int]:
        print("rmul", other)
        return NotImplemented


class Holder:
    def __init__(self) -> None:
        self.items = [1]


def note(items: list[int], value: Items) -> Items:
    print("right", items)
    items.append(2)
    return value


def add(value: Items) -> None:
    items = [1]
    alias = items
    items += value
    print(items, alias)


def either(value: Reflected | Deferring) -> None:
    items = [1]
    alias = items
    items += value
    print(items, alias)


def places(value: Items) -> None:
    holder = Holder()
    alias = holder.items
    holder.items += value
    print(holder.items, alias)
    rows = [[1], [2]]
    row = rows[1]
    rows[1] += value
    print(rows, row)
    table = {"a": [1]}
    table["a"] += value
    print(table)
    items = [1, 2, 3]
    items[1:2] += value
    print(items)


def itself(items: list[int]) -> None:
    items += items
    items += (3, 4)
    items += {5: 6}
    items += range(2)
    items += (item for item in [9])
    print(items)


def builtin(items: list[int], value: list[int] | tuple[int, ...] | None) -> None:
    if value is not None:
        items += value
    print(items)


def errors() -> None:
    items = [1]
    try:
        items += Failing()
    except ValueError as error:
        print(error, items)
    try:
        items += Endless()
    except KeyError as error:
        print(error, items)


def order() -> None:
    items = [1]
    items += note(items, Deferring())
    print(items)
    items = [1]
    items += note(items, Reflected())
    print(items)
    items *= Count()
    print(items)


for value in (Items(), Reflected(), Deferring(), Sometimes(True), Sometimes(False)):
    add(value)
    places(value)
either(Reflected())
either(Deferring())
itself([1])
builtin([1], [2])
builtin([1], (3,))
errors()
order()

# These cannot be objects of the classes above.
made = (number * 2 for number in [3])
built = [1]
built += map(int, ["2"])
built += made
print(built)
