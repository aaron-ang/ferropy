from typing import Final, ClassVar


def noisy(tag: str) -> int:
    print("noisy", tag)
    return len(tag)


class K:
    first = noisy("abc")
    second: ClassVar[int] = first + 1
    third: Final = "t"
    n = 0
    type = 5
    match = [i for i in range(3)]

    def __init__(self, items: list[int], loop: str | None = None) -> None:
        self.items = items
        self.loop = loop
        self.move = 1.5
        self.fn = (1, "a")

    def ref(self) -> int:
        return len([x + self.n for x in self.items if x > self.n])

    def inc(self) -> None:
        self.n += 1

    def drop(self) -> None:
        del self.items

    def big(self) -> int:
        return max(self.items, key=lambda x: -x * self.move)

    def self_(self) -> "K":
        return self


k = K([3, 1, 2])
print(K.first, k.second, k.third, K.type, k.match, k.move, k.fn[1])
k.inc()
k.inc()
print(k.ref(), K.n, k.n, k.big(), k.self_() is k)
print("<__main__.K object at 0x" in repr(k), str(k) == repr(k))
print([k][0] == k, k == 3, (k, 1) == (k, 1))


class L:
    def __init__(self, v: int) -> None:
        self.v = v


def pick(x: K | L | int | None) -> str:
    if isinstance(x, K):
        return "K" + str(len(x.items))
    if isinstance(x, (L, int)):
        if isinstance(x, L):
            return "L" + str(x.v)
        return "int" + str(x)
    return "none"


print(pick(k), pick(L(4)), pick(7), pick(None), pick(True))
mixed = [k, L(1)]
print(mixed[0] is k, mixed[1] is k, len(mixed), k in mixed)
for m in mixed:
    if isinstance(m, L):
        print("L", m.v)
    else:
        print("K", m.ref())


def deep(l: L, n: int) -> int:
    return deep(l, n + 1)


def fresh(v: L = L(8)) -> int:
    v.v += 1
    return v.v


print(fresh(), fresh())


class Rec:
    def go(self) -> int:
        return self.go()


def late() -> "Later":
    return Later()


class Later:
    pass


print(isinstance(late(), Later))
k.drop()


def opt(l: L | None = None, *, x: int = 0) -> int:
    return x if l is None else l.v


print(opt(), opt(L(3)), opt(x=2))
