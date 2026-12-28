class P:
    def __init__(self, name: str, answer: bool, shrink: "list[list[P]]", by: int) -> None:
        self.name = name
        self.answer = answer
        self.shrink = shrink
        self.by = by

    def __eq__(self, other: object) -> bool:
        print("eq", self.name)
        for x in self.shrink:
            for _ in range(min(self.by, len(x))):
                x.pop()
        return self.answer

    def __lt__(self, other: "P") -> bool:
        print("lt", self.name, other.name)
        return True

    def __le__(self, other: "P") -> bool:
        print("le", self.name, other.name)
        return False

    def __gt__(self, other: "P") -> bool:
        print("gt", self.name, other.name)
        return False


def pair(size: int, by: int, answer: bool, both: bool) -> "tuple[list[P], list[P]]":
    shrink: list[list[P]] = []
    a = [P("a" + str(i), answer or i + 1 < size, shrink, by) for i in range(size)]
    b = [P("b" + str(i), answer, shrink, by) for i in range(size)]
    shrink.append(a)
    if both:
        shrink.append(b)
    return a, b


def quiet(name: str, answer: bool) -> P:
    return P(name, answer, [], 0)


def compare(size: int, by: int, answer: bool, both: bool) -> None:
    print("case", size, by, answer, both)
    a, b = pair(size, by, answer, both)
    print(a == b, len(a), len(b))
    a, b = pair(size, by, answer, both)
    print(a != b, len(a), len(b))
    a, b = pair(size, by, answer, both)
    print(a < b, len(a), len(b))
    a, b = pair(size, by, answer, both)
    print(a <= b, len(a), len(b))
    a, b = pair(size, by, answer, both)
    print(a > b, len(a), len(b))
    a, b = pair(size, by, answer, both)
    print([a] == [b], len(a), len(b))
    a, b = pair(size, by, answer, both)
    print((a, 1) == (b, 1), (a, 1) != (b, 2))
    a, b = pair(size, by, answer, both)
    print({"k": a} == {"k": b}, len(a), len(b))
    a, b = pair(size, by, answer, both)
    print([a, [quiet("c", False)]] == [b, [quiet("d", False)]])
    a, b = pair(size, by, answer, both)
    print([a, [quiet("c", False)]] < [b, [quiet("d", False)]])
    a, b = pair(size, by, answer, both)
    print(a in [b], len(a), len(b))


for size in range(1, 4):
    for by in range(3):
        for case in range(4):
            compare(size, by, case > 1, case % 2 == 1)


class Outer:
    def __init__(self, lists: "list[list[list[Outer]]]") -> None:
        self.lists = lists

    def __eq__(self, other: object) -> bool:
        for x in self.lists:
            while x:
                x.pop()
        return False

    def __lt__(self, other: "Outer") -> bool:
        return False

    def __le__(self, other: "Outer") -> bool:
        return False


def nested() -> "tuple[list[list[Outer]], list[list[Outer]]]":
    lists: list[list[list[Outer]]] = []
    a = [[Outer(lists)]]
    b = [[Outer(lists)]]
    lists.append(a)
    lists.append(b)
    return a, b


c, d = nested()
print(c == d, len(c), len(d))
c, d = nested()
print(c != d, len(c), len(d))
c, d = nested()
print(c < d, len(c), len(d))
c, d = nested()
print(c <= d, len(c), len(d))
c, d = nested()
print([c] == [d], [c] < [d])


class Swap:
    def __init__(self, lists: "list[list[list[Swap]]]", low: bool) -> None:
        self.lists = lists
        self.low = low

    def __eq__(self, other: object) -> bool:
        for x in self.lists:
            x[0] = [Swap([], True)]
        return False

    def __lt__(self, other: "Swap") -> bool:
        return self.low


lists: list[list[list[Swap]]] = []
e = [[Swap(lists, False)]]
f = [[Swap(lists, False)]]
lists.append(e)
print(e < f)
