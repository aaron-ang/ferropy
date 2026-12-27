class K:
    def __init__(self, x: int) -> None:
        self.x = x

    def __eq__(self, other: object) -> bool:
        global g
        g = K(100)
        return isinstance(other, K) and other.x == self.x

    def __hash__(self) -> int:
        global g
        g = K(self.x + 1)
        return hash(("k", self.x))


g = K(1)


class H:
    def __init__(self) -> None:
        self.k = K(1)
        self.ks = [K(1), K(2)]
        self.t = (K(1), 2)

    def replace(self) -> None:
        self.k = K(5)


h = H()
print(g == K(1), g.x)
g = K(1)
print(K(1) == g, g.x)
print(h.k == K(1), h.k == h.k, h.k in h.ks, h.t == (K(1), 2))
print({g: 1} == {K(g.x): 1})
print(hash(g) == hash(K(g.x)))
print(K(1) == K(1) == K(1), K(1) != K(2) == K(2))
frozen = frozenset({K(1), K(2)})
print(frozen == {K(2), K(1)}, hash(frozen) == hash(frozenset({K(2), K(1)})), frozen in {frozen})
print(sorted([(K(1), 2), (K(1), 1)], key=lambda p: p[1])[0][1])
u: K | None = K(1)
print(u == None, u is None, u == K(1), None == u)
v: K | int = 5
print(v == 5, v == K(5))
