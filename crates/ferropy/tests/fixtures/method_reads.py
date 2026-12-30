from collections.abc import Callable


class Counter:
    def __init__(self, start: int) -> None:
        self.total = start

    def bump(self, by: int = 1, *, times: int = 1) -> int:
        self.total += by * times
        return self.total

    def reader(self) -> Callable[..., int]:
        held = self.bump
        return held

    @staticmethod
    def double(k: int) -> int:
        return k * 2

    @classmethod
    def named(cls, start: int) -> "Counter":
        return cls(start)


class Doubled(Counter):
    def bump(self, by: int = 1, *, times: int = 1) -> int:
        self.total += 2 * by * times
        return self.total

    def via_base(self) -> Callable[..., int]:
        return Counter.bump


def make(tag: str, start: int) -> Counter:
    print("make", tag)
    return Counter(start)


def apply(fn: Callable[..., int], times: int) -> int:
    return fn(times)


def choose(flag: bool, c: Counter) -> Callable[..., int]:
    if flag:
        return c.bump
    return c.reader()


c = Counter(1)
d = Doubled(10)
base: Counter = d
print(base.bump(), base.bump(by=3, times=2))
read_through_base = base.bump
print(read_through_base(2), read_through_base(by=1, times=2))

f = c.bump
print(f(), f(4), f(by=5), f(2, times=3))
print(c.total)
g = Counter.bump
print(g(c, 1), g(d, 1), Counter.bump(d))
h = d.bump
print(h(), apply(h, 2), apply(c.bump, 3))
print(Counter.double(4), c.double(5), Counter.double == c.double)
mk = Counter.named
print(mk(7).total, mk(8).total, Doubled.named(9).total)
print(Doubled.named == Counter.named, mk == Counter.named)
print(choose(True, c)(), choose(False, c)(1, times=2))
items: list[Callable[..., int]] = [c.bump, d.bump, c.reader()]
print([fn(1) for fn in items], d.via_base()(d, 2))
table = {"c": c.bump, "d": d.bump}
print(table["c"](1), table["d"](1))

ones = make("one", 1).bump
print("after make", ones(5))
print(make("two", 2).double(3))
print(make("x", 4).bump == make("y", 4).bump)

keep = c.bump
c = Counter(100)
print(keep(1), c.bump(1))
del c
print(keep(1))
print(d.bump == d.bump, d.bump != keep, keep == d.bump)
seen = {d.bump: "d", keep: "keep"}
print(seen[d.bump], len(seen), len({Counter.bump, Counter.bump}))
print(Doubled.bump == Counter.bump, Counter.double == Counter.double)
