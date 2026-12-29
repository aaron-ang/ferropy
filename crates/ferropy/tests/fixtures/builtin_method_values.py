from typing import Callable


def each(f: Callable[[int], None], n: int) -> None:
    for i in range(n):
        f(i)


def keep(f: Callable[[int], None]) -> Callable[[int], None]:
    return f


class Bus:
    def __init__(self) -> None:
        self.handlers: list[Callable[[int], None]] = []

    def emit(self, n: int) -> None:
        for h in self.handlers:
            h(n)


xs: list[int] = [3, 1, 2]
each(xs.append, 3)
print(xs)
add = xs.append
add(9)
print(xs)
keep(xs.append)(10)
seen: set[int] = set()
bus = Bus()
bus.handlers.append(xs.append)
bus.handlers.append(seen.add)
bus.emit(42)
print(xs, sorted(seen))
ys = xs
xs = [0]
add(11)
print(xs, ys)
d = {"a": 1, "b": 2}
print(list(map(d.get, ["a", "z"])), list(filter(d.get, ["a", "z"])))
print(sorted([1, 2, 3], key=ys.index), sorted([1, 2, 3], key=ys.count))
print(xs.append == xs.append, xs.append == ys.append, add == ys.append)
get = d.get
print(get("a"), get("q"), get("q", 5))
pop = ys.pop
print(pop(), pop(0), ys)
print(list(map([1, 2, 3].pop, [0, 0])))
clear = seen.clear
clear()
print(len(seen))
print(len(list(map({1, 2}.union, [[3], [4]]))))
print(len(list(map(set.union, [{1}], [{2}]))))
s = "a,b"
print(list(map(s.split, [",", "a"])), list(map(seen.update, [[1]])), len(seen))
upd = seen.update
upd([4], (5,))
upd()
print(sorted(seen), upd == seen.update, list(map({1, 2}.isdisjoint, [[1]])))
b = b"hello"
print(list(map(b.startswith, [b"he", b"x"])), b.count(b"l"))
starts = b.startswith
print(starts(b"h"), starts(b"e", 1), starts(b"l", 1, 2))
fs = [xs.append, xs.remove]
fs[0](8)
fs[1](0)
print(xs)
ins = xs.insert
ins(0, 7)
ext = xs.extend
ext([1, 2])
ext((5,))
print(xs)
try:
    xs.clear()
    p = xs.pop
    p()
except IndexError as e:
    print(type(e).__name__)
c = (1 + 2j).conjugate
print(c())
print(list(map((1, 2, 1).count, [1, 2, 3])))
z: complex = 1 + 2j
f = z.conjugate
print(f())
n = 5
f = n.conjugate
print(f())
x = 2.5
g = x.conjugate
print(g())
