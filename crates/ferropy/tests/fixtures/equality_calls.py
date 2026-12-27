class P:
    def __init__(self, x: int) -> None:
        self.x = x

    def __eq__(self, other: object) -> bool:
        print("eq", self.x)
        if self.x == 13:
            raise ValueError("thirteen")
        if not isinstance(other, P):
            return NotImplemented
        return self.x == other.x

    def __hash__(self) -> int:
        print("hash", self.x)
        return self.x % 3


class Q(P):
    def __eq__(self, other: object) -> bool:
        print("Q.eq")
        return super().__eq__(other)


class R(P):
    def __hash__(self) -> int:
        return super().__hash__() + 1


a, b = P(1), P(4)
print(a == b, a != b, a == 1, 1 == a, a != "x", a == a)
q = Q(1)
print(a == q, q == a, q != 5)
try:
    print(hash(q))
except TypeError:
    print("unhashable")
print(hash(R(4)))
xs = [a, b]
print(b in xs, P(1) in xs, P(7) in xs, a in (b, a))
d = {a: "a", b: "b"}
print(d[P(1)], d[P(4)], P(7) in d, d.get(P(1)), len(d))
d[P(4)] = "c"
print(len(d))
print([P(1), 2] == [P(1), 2], (P(1),) == (P(1), 2), {1: P(1)} == {1: P(2)})
try:
    print(P(13) == P(13))
except ValueError as e:
    print("raised", e)
try:
    print([P(13)] == [P(13)])
except ValueError as e:
    print("raised", e)
try:
    print({P(1): 1}[P(13)])
except (ValueError, KeyError) as e:
    print("raised")
