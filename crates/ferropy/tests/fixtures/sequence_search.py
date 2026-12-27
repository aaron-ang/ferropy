class P:
    def __init__(self, x: int) -> None:
        self.x = x

    def __eq__(self, other: object) -> bool:
        if self.x < 0:
            print("shrink")
            while len(ps) > 1:
                ps.pop()
            return True
        return isinstance(other, P) and self.x == other.x


ps: list[P] = [P(1), P(2), P(1)]
print(ps.index(P(1)), ps.index(P(1), 1), ps.index(P(1), -1), ps.count(P(1)), ps.count(P(9)))
ps.remove(P(1))
print(len(ps), ps[0].x)
try:
    ps.remove(P(9))
except ValueError as e:
    print("missing")
try:
    print(ps.index(P(1), 0, 1))
except ValueError as e:
    print("missing")
ps = [P(1), P(2), P(-3), P(4)]
ps.remove(P(-3))
print(len(ps))
ps = [P(1), P(2), P(-3), P(4)]
print(ps.count(P(5)), len(ps))
xs = [1, 2.0, True, "a", 1]
print(xs.index(2), xs.count(1), xs.index(1, 1), xs.index("a", -10**30, 10**30))
xs.remove(True)
print(xs)
t = (1, "b", 1.0, None)
print(t.index(None), t.count(1), t.index(1, 1, 3), t.index("b", -3))
try:
    print(t.index(1, 5))
except ValueError as e:
    print("missing")
nan = (1e999 - 1e999)
ns = [nan, 1.0]
print(ns.index(nan), ns.count(nan), ns.count((1e999 - 1e999)))


def order(tag: str, value: int) -> int:
    print(tag)
    return value


print([1, 2, 3].index(order("a", 2), order("b", 0), order("c", 3)))
bs = [P(1)]
bs.count(P(1))
