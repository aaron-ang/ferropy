from collections.abc import Callable, Iterator
from typing import Generic, TypeVar

S = TypeVar("S", str, list[int])
T = TypeVar("T")


class Bag:
    def __init__(self, items: list[int]) -> None:
        self.items = items

    def __len__(self) -> int:
        print("len of Bag")
        return len(self.items)

    def __contains__(self, item: int) -> bool:
        print("contains", item)
        return item in self.items


class Open(Bag):
    def __contains__(self, item: object) -> bool:
        print("open", item)
        return True


class Same(Bag):
    pass


class Pages:
    def __iter__(self) -> Iterator[int]:
        for page in [1, 2, 3]:
            print("page", page)
            yield page


class Flags:
    def __contains__(self, item: bool) -> bool:
        return item


class Prices:
    def __contains__(self, item: float | None) -> bool:
        print("price", item)
        return item is None

    def __del__(self) -> None:
        print("released")


class Names:
    def __contains__(self, item: str | None) -> bool:
        return item is None or item != "b"


class Box(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def __contains__(self, item: T) -> bool:
        print("box", item)
        return item == self.item


class Failing:
    def __len__(self) -> int:
        raise ValueError("len")

    def __contains__(self, item: object) -> bool:
        raise ValueError("contains")


class Point:
    def __init__(self, x: int) -> None:
        self.x = x

    def __eq__(self, other: object) -> bool:
        print("eq", self.x)
        return isinstance(other, Point) and self.x == other.x

    def __hash__(self) -> int:
        return self.x


class Points:
    def __contains__(self, item: Point) -> bool:
        return item.x == 1


def say(n: int) -> int:
    print("say", n)
    return n


def pick(value: list[int] | Bag | Pages) -> list[int] | Bag | Pages:
    print("pick")
    return value


def ints(value: list[int] | Bag | Pages | dict[int, str] | set[int] | bytes) -> None:
    print(say(2) in value, say(9) not in value)


def names(value: str | list[str] | Names, name: str) -> bool:
    return name in value


def flags(value: tuple[bool, ...] | Flags) -> bool:
    return True in value


def boxes(value: list[int] | Box[int]) -> bool:
    return 3 in value


def prices(value: list[float | None] | Prices, item: float | None) -> bool:
    return item in value


def points(value: list[Point] | dict[Point, int] | Points) -> bool:
    return Point(1) in value


def sizes(value: list[int] | Bag | str | dict[str, int] | Failing) -> int:
    return len(value)


def broken(value: list[int] | Failing) -> bool:
    return 1 in value


def kind(value: int, group: list[int] | frozenset[int]) -> str:
    match value:
        case 1 if value in group:
            return "one"
        case _:
            return "other" if value not in group else "member"


for group in ([1, 2], Bag([2]), Same([2]), Open([]), Pages(), {2: "b"}, {9}, b"\x02"):
    ints(group)
print(say(1) in pick([1]), say(3) in pick(Bag([3])), say(2) in pick(Pages()))
print(say(1) < say(2) in pick([2]), 5 < say(2) in pick([2]))
print(names("banana", "an"), names(["an"], "an"), names(Names(), "an"), names(Names(), "b"))
print(flags((False,)), flags(Flags()), boxes([3]), boxes(Box(3)), boxes(Box(4)))
print(prices(Prices(), True), prices(Prices(), 2), prices(Prices(), None), prices([1.0], 1))
print(points([Point(0), Point(1)]), points({Point(1): 1}), points(Points()))
print(sizes([1]), sizes(Bag([1, 2])), sizes("aé"), sizes({}))
for call in (lambda: sizes(Failing()), lambda: broken(Failing())):
    try:
        print(call())
    except ValueError as error:
        print(error)
print(kind(1, [1]), kind(1, frozenset()), kind(2, frozenset({2})))

measured: list[list[int] | Bag | str] = [[1, 2], Bag([1]), ""]
print(list(map(len, measured)), max(measured, key=len) == [1, 2])
measure: Callable[[str], int] = len
print(measure("abc"))


def replace_and_search(value: list[int] | set[int]) -> bool:
    def put() -> int:
        nonlocal value
        value = {5}
        return 5

    return put() in value


def constrained(value: S) -> int:
    return len(value)


shared: list[str] | str = "hello"


def swap() -> str:
    global shared
    shared = ["ell"]
    return "ell"


# The needle runs first, and can replace the haystack.
print(replace_and_search([1]), swap() in shared, len(shared))
print(constrained("ab"), constrained([1]))


def mistyped(value: str | list[int] | set[int] | None, needle: int | list[int]) -> bool:
    return needle in value  # type: ignore


for haystack, needle in (("1", 1), ({1}, [1]), (None, 1)):
    try:
        print(mistyped(haystack, needle))
    except TypeError:
        print("TypeError")


def suppressed(maybe: list[int] | None, items: T, bag: Bag | None, count: int) -> None:
    print(len(maybe), len(items), len(bag))  # type: ignore
    try:
        print(len(count))  # type: ignore
    except TypeError:
        print("TypeError")


suppressed([1], "ab", Bag([1, 2, 3]), 1)
try:
    suppressed(None, [1], None, 1)
except TypeError:
    print("TypeError")


class Tests:
    def __contains__(self, test: Callable[..., bool]) -> bool:
        return test()


def yes() -> bool:
    return True


def search(tests: list[Callable[..., bool]] | Tests) -> bool:
    return yes in tests


print(yes in Tests(), search(Tests()), search([yes]), search([]))


class Unpacks:
    def __contains__(self, function: Callable[[int], int]) -> bool:
        return function(*(1,)) == 1


def identity(n: int) -> int:
    return n


print(identity in Unpacks())
