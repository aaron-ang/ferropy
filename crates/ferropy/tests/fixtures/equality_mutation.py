def empty() -> None:
    while xs:
        xs.pop()
    s.clear()
    for m in ms:
        if m in d:
            del d[m]


class M:
    def __init__(self, x: int, xs: "list[M]", s: "set[M]", d: "dict[M, int]") -> None:
        self.x = x
        self.xs = xs
        self.s = s
        self.d = d
        self.armed = False

    def __eq__(self, other: object) -> bool:
        if self.armed:
            self.armed = False
            empty()
        return isinstance(other, M) and self.x == other.x

    def __hash__(self) -> int:
        return 1


xs: list[M] = []
s: set[M] = set()
d: dict[M, int] = {}
ms: list[M] = []


def fill() -> None:
    empty()
    for i in range(3):
        m = M(i, xs, s, d)
        xs.append(m)
        ms.append(m)
        s.add(m)
        d[m] = i


def probe(x: int) -> M:
    m = M(x, xs, s, d)
    m.armed = True
    return m


def arm() -> None:
    for m in xs:
        m.armed = True


fill()
print(probe(2) in xs, len(xs))
fill()
arm()
print(probe(2) in xs, len(xs))
fill()
arm()
print(probe(2) in s, len(s))
fill()
arm()
print(probe(2) in d, len(d))
fill()
arm()
d[probe(2)] = 5
print(len(d))
fill()
arm()
s.add(probe(1))
print(len(s))
fill()
arm()
print(xs == [M(0, xs, s, d), M(1, xs, s, d), M(2, xs, s, d)], len(xs))
fill()
arm()
try:
    print(d == {M(i, xs, s, d): i for i in range(3)})
except RuntimeError as e:
    print("changed")
fill()
arm()
try:
    print(d[probe(2)])
except KeyError:
    print("missing")
fill()
arm()
try:
    s.remove(probe(2))
except KeyError:
    print("missing")
fill()
arm()
t = {M(5, xs, s, d), M(6, xs, s, d)}
print(len(s | t), len(s))


class Shorten:
    def __eq__(self, other: object) -> bool:
        longer.pop()
        return True


shorter = [Shorten()]
longer = [Shorten(), Shorten()]
print(shorter < longer, len(longer))
longer = [Shorten(), Shorten()]
print(shorter >= longer, len(longer))


class Revived:
    def __eq__(self, other: object) -> bool:
        if armed[0]:
            shrinking.clear()
        return False

    def __hash__(self) -> int:
        return 1

    def __del__(self) -> None:
        if armed[0]:
            count[0] += 1
            shrinking.add(count[0])


armed = [False]
count = [0]
shrinking: set[object] = {Revived(), Revived()}
steady: set[object] = {Revived(), Revived()}
armed[0] = True
print([steady] == [shrinking])
armed[0] = False


class Vanishing:
    def __eq__(self, other: object) -> bool:
        emptied.clear()
        return True

    def __hash__(self) -> int:
        return 1


emptied: set[object] = {Vanishing()}
full: set[object] = {Vanishing()}
print([full] == [emptied], len(emptied))
