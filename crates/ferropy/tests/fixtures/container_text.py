class Node:
    def __init__(self, name: str) -> None:
        self.name = name
        self.kids: list[Node] = []
        self.map: dict[str, Node] = {}

    def __repr__(self) -> str:
        return f"{self.name}:{self.kids}{self.map}"


a = Node("a")
b = Node("b")
a.kids.append(b)
b.kids.append(a)
b.map["a"] = a
print(a)
print([a, a.kids])


class S:
    def __init__(self) -> None:
        self.s: set[S] = set()
        self.f: frozenset[S] = frozenset()

    def __repr__(self) -> str:
        return f"S({self.s}, {self.f})"


s = S()
s.s.add(s)
s.f = frozenset([s])
print(s)
print(s.f)

box: list["Loud"] = []
d: dict["Loud", int] = {}


class Loud:
    def __init__(self, n: int) -> None:
        self.n = n

    def __repr__(self) -> str:
        print("repr", self.n)
        if self.n == 0:
            box.append(Loud(5))
            box[1] = Loud(9)
        if self.n == 7:
            del box[:]
            for k in [x for x in d]:
                del d[k]
        return f"L{self.n}"


box.append(Loud(0))
box.append(Loud(1))
print(box)
print(Loud(1), Loud(2))
print(Loud(1), "x", Loud(2), sep="-", end=".\n")
box[0] = Loud(7)
print(box, box)
d[Loud(7)] = 3
d[Loud(8)] = 4
print(d)


class Bad:
    def __repr__(self) -> str:
        raise ValueError("no")


l = [Bad()]
for _ in range(2):
    try:
        print("a", l)
    except ValueError as e:
        print("caught", e)


class Shy:
    def __repr__(self) -> str:
        raise NotImplementedError


missing: dict[Shy, int] = {}
absent: set[Shy] = set()
for i in range(2):
    try:
        if i == 0:
            print(missing[Shy()])
        else:
            absent.remove(Shy())
    except KeyError:
        print("missing")
