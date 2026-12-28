from typing import Self


class Rank:
    def __init__(self, n: int, tag: str) -> None:
        self.n = n
        self.tag = tag

    def __lt__(self, other: "Rank") -> bool:
        return self.n < other.n

    def __le__(self, other: "Rank") -> bool:
        return self.n <= other.n

    def __gt__(self, other: "Rank") -> bool:
        return self.n > other.n

    def __ge__(self, other: "Rank") -> bool:
        return self.n >= other.n


class Lone:
    def __init__(self, n: int, tag: str) -> None:
        self.n = n
        self.tag = tag

    def __lt__(self, other: "Lone") -> bool:
        return self.n < other.n


def tags(items: list[Rank]) -> list[str]:
    return [item.tag for item in items]


def by_rank(item: Rank) -> Rank:
    return item


def lone_tags(items: list[Lone]) -> list[str]:
    return [item.tag for item in items]


a = [Rank(1, "a"), Rank(2, "b")]
b = [Rank(1, "c"), Rank(3, "d")]
print(a < b, a > b, a <= b, a >= b)
print((Rank(2, "x"),) < (Rank(2, "y"), Rank(0, "z")), (Rank(2, "x"),) > (Rank(2, "y"),))

items = [Rank(3, "c"), Rank(1, "a"), Rank(2, "b"), Rank(1, "a2")]
print(tags(sorted(items)), tags(sorted(items, reverse=True)))
print(tags(sorted(items, key=by_rank)), tags(sorted(items, key=lambda item: (item, item.n))))
print(tags(sorted(items, key=lambda item: (item, item.n), reverse=True)))

work = [Rank(2, "p"), Rank(1, "q"), Rank(2, "r")]
work.sort()
print(tags(work))
work.sort(reverse=True)
print(tags(work))
work.sort(key=by_rank)
print(tags(work))

lone = [Lone(2, "a"), Lone(1, "b"), Lone(1, "c"), Lone(2, "d")]
print(min(lone).tag, max(lone).tag)
print(lone_tags(sorted(lone)), lone_tags(sorted(lone, reverse=True)))


class Odd:
    def __init__(self, n: int, tag: str) -> None:
        self.n = n
        self.tag = tag

    def __lt__(self, other: "Odd") -> bool:
        return self.n % 3 < other.n % 3


odds = [Odd(1, "a"), Odd(2, "b"), Odd(0, "c"), Odd(1, "d"), Odd(2, "e")]
ordered = sorted(odds)
print(len(ordered), sorted([item.tag for item in ordered]))


class Version:
    def __init__(self, number: int) -> None:
        self.number = number

    def __lt__(self, other: Self) -> bool:
        return self.number < other.number


class Loose:
    def __init__(self, number: int) -> None:
        self.number = number

    def __lt__(self, other: "Loose | int") -> bool:
        return self.number < (other if isinstance(other, int) else other.number)

    def __gt__(self, other: "Loose | int") -> bool:
        return self.number > (other if isinstance(other, int) else other.number)


class Problem(Exception):
    def __init__(self, level: int) -> None:
        super().__init__(level)
        self.level = level

    def __lt__(self, other: Exception) -> bool:
        return isinstance(other, Problem) and self.level < other.level


print([v.number for v in sorted([Version(2), Version(1)])])
print((1, Version(1)) < (1, Version(2)), [Version(1)] < [], (Version(1), 2) < (Version(3), 1))
mixed: list[Loose | int] = [Loose(3), 2, Loose(1), 5]
print([m if isinstance(m, int) else m.number for m in sorted(mixed)])
print([p.level for p in sorted([Problem(3), Problem(1), Problem(2)])])
print([Problem(1)] < [Problem(2)], max(Problem(1), Problem(4)).level)
