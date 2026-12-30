from typing import Callable


class P:
    def __init__(self, x: int, y: int) -> None:
        self.x = x
        self.y = y

    def norm(self) -> int:
        return self.x * self.x + self.y * self.y

    def dist(self, other: "P") -> int:
        return abs(self.x - other.x) + abs(self.y - other.y)

    def near(self, other: "P") -> bool:
        return self.dist(other) < 3

    @staticmethod
    def sx(p: "P") -> int:
        return p.x

    @classmethod
    def of(cls, x: int) -> "P":
        return cls(x, -x)

    def __repr__(self) -> str:
        return f"P({self.x}, {self.y})"

    def ordered(self, ps: list["P"]) -> list["P"]:
        return sorted(ps, key=self.dist)


class Q(P):
    def dist(self, other: P) -> int:
        return -super().dist(other)

    def __repr__(self) -> str:
        return f"Q({self.x}, {self.y})"


def make(q: bool) -> P:
    print("make", q)
    return Q(1, 1) if q else P(1, 1)


def apply(f: Callable[[P], int], p: P) -> int:
    return f(p)


def table(ps: list[P], m: P | None) -> None:
    if m is not None:
        print(sorted(ps, key=m.dist))


ps = [P(3, 4), Q(1, 2), P(0, 1)]
print(sorted(ps, key=P.norm), sorted(ps, key=make(False).dist), sorted(ps, key=make(True).dist))
print(min(ps, key=P.sx), max(ps, key=ps[0].sx))
print(list(map(P.norm, ps)), list(map(make(True).dist, ps)), list(filter(ps[1].near, ps)))
print(list(map(P.of, [1, 2])), list(map(Q.of, [1, 2])), list(map(ps[1].of, [4])))
print(apply(ps[0].dist, ps[1]), apply(ps[1].dist, ps[0]), apply(P.norm, ps[0]))
ps.sort(key=ps[1].dist)
print(ps, ps[0].ordered(ps))
table(ps, ps[1])
