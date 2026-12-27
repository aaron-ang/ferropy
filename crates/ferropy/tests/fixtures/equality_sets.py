class P:
    def __init__(self, x: int, y: int) -> None:
        self.x = x
        self.y = y

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, P):
            return NotImplemented
        if self.x < 0 or other.x < 0:
            raise ValueError("negative")
        return self.x == other.x

    def __hash__(self) -> int:
        return 7


def xs(s: set[P]) -> list[int]:
    return sorted([p.x for p in s])


def ys(s: set[P]) -> list[int]:
    return sorted([p.y for p in s])


a = {P(1, 0), P(2, 0), P(3, 0)}
b = {P(2, 1), P(3, 1), P(4, 1)}
print(xs(a | b), xs(a & b), xs(a - b), xs(a ^ b))
print(ys(a | b), ys(a - b), ys(a ^ b))
print(a == b, a == {P(3, 9), P(2, 9), P(1, 9)}, a < b, a <= a, {P(1, 1)} < a, a > {P(1, 5)}, a >= b, a != b)
print(a.isdisjoint(b), a.isdisjoint({P(9, 9)}), a.isdisjoint([P(1, 1)]), a.issubset([P(1, 1), P(2, 2), P(3, 3)]))
print(a.issuperset([P(1, 1)]), a.issuperset(b))
c = set(a)
c.update(b, [P(1, 7), P(5, 7)])
print(xs(c), ys(c))
c.intersection_update(b)
print(xs(c))
c.difference_update([P(2, 2)])
print(xs(c))
c.symmetric_difference_update({P(3, 3), P(8, 8)})
print(xs(c))
c.discard(P(8, 0))
c.discard(P(80, 0))
c.add(P(4, 100))
print(xs(c), ys(c))
print(xs(a.union([P(1, 1), P(6, 6)])), xs(a.intersection([P(1, 1), P(6, 6)])), xs(a.difference([P(1, 1)])))
print(xs(set(frozenset(a) | b)), hash(frozenset(a)) == hash(frozenset({P(3, 3), P(1, 1), P(2, 2)})))
bad = {P(-1, 0)}
for i in range(8):
    try:
        if i == 0:
            print(len(a | bad))
        elif i == 1:
            print(len(a & bad))
        elif i == 2:
            print(len(a - bad))
        elif i == 3:
            print(len(a ^ bad))
        elif i == 4:
            a.update(bad)
        elif i == 5:
            a.remove(P(-1, 0))
        elif i == 6:
            print(a.isdisjoint(bad))
        else:
            print(P(-1, 0) in a)
    except ValueError as e:
        print(i, "raised", len(a))
k: dict[tuple[P, int], str] = {(P(1, 1), 1): "a", (P(2, 2), 1): "b"}
print(k[(P(2, 0), 1)], (P(2, 0), 2) in k, len(k))
k[(P(1, 9), 1)] = "z"
print([key[0].y for key in k], [v for v in k.values()])
del k[(P(1, 0), 1)]
print(len(k), {i: P(i, i) for i in range(3)} == {i: P(i, 0) for i in range(3)})
f: set[frozenset[P]] = {frozenset({P(1, 1)}), frozenset({P(1, 2)}), frozenset({P(2, 2)})}
print(len(f), frozenset({P(2, 0)}) in f, {P(2, 0)} in f)
print([[P(1, 1)], (P(2, 2), {3: P(3, 3)})] == [[P(1, 0)], (P(2, 0), {3: P(3, 0)})])
nested: set[frozenset[frozenset[P]]] = {
    frozenset({frozenset({P(1, 1)}), frozenset({P(2, 2)})}),
    frozenset({frozenset({P(3, 3)}), frozenset({P(4, 4)})}),
}
print(frozenset({frozenset({P(4, 0)}), frozenset({P(3, 0)})}) in nested)
print(frozenset({frozenset({P(2, 0)}), frozenset({P(3, 0)})}) in nested)
print([frozenset({(P(1, 1), 2), (P(2, 2), 1)}), 1] == [frozenset({(P(2, 0), 1), (P(1, 0), 2)}), 1])
print([frozenset({(P(1, 1), 2), (P(2, 2), 1)}), 1] == [frozenset({(P(2, 0), 2), (P(1, 0), 1)}), 1])


class Counted:
    def __init__(self, x: int) -> None:
        self.x = x

    def __eq__(self, other: object) -> bool:
        if strict[0]:
            raise ValueError("compared")
        return isinstance(other, Counted) and self.x == other.x

    def __hash__(self) -> int:
        hashes[0] += 1
        return 1


strict = [False]
hashes = [0]
counted = {Counted(1), Counted(2)}
names = {Counted(1): "a", Counted(2): "b"}
strict[0] = True
print(len(set(counted)), len(frozenset(counted)), len(counted.copy()), len(set() | counted))
grown: set[Counted] = set()
grown.update(counted)
copied = {**names}
print(len(grown), len(copied))
match names:
    case {**rest}:
        print(len(rest))
print(hashes)
print([{P(1, 0)}, {P(2, 0)}] == [{P(1, 0)}, {P(2, 0), P(3, 0)}])
print(({P(1, 0)}, {4, 5}) == ({P(1, 0)}, {4}), ({P(1, 0)}, {4, 5}) == ({P(1, 0)}, {5, 4}))
