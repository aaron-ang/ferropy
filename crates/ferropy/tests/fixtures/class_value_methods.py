
from collections.abc import Callable


class Base:
    handler: Callable[[int], int] = abs
    maker: type[int] = int

    def __init__(self, n: int = 0) -> None:
        self.n = n

    @classmethod
    def build(cls, *args: int, scale: int = 1) -> "Base":
        return cls(sum(args) * scale)

    @staticmethod
    def label(prefix: str = "b") -> str:
        return prefix + "ase"

    def shared(self, more: int) -> int:
        return self.n + more

    def me(self) -> str:
        return type(self).label() + type(self).__name__

    def again(self) -> "Base":
        return type(self)(self.n + 1)

    def same(self, other: object) -> bool:
        return isinstance(other, type(self))


class Derived(Base):
    @classmethod
    def build(cls, *args: int, scale: int = 1) -> "Derived":
        return cls(-sum(args) * scale)

    @staticmethod
    def label(prefix: str = "d") -> str:
        return prefix + "erived"


class Other:
    tag: str = "o"

    @staticmethod
    def label(prefix: str = "z") -> str:
        return prefix + "ther"


class Third:
    tag: int = 3

    @staticmethod
    def label(prefix: str = "t") -> str:
        return prefix + "hird"


def say(text: str) -> str:
    print("say", text)
    return text


def pick(derived: bool) -> type[Base]:
    print("pick", derived)
    return Derived if derived else Base


def use(c: type[Base]) -> None:
    print(c.build(1, 2, scale=3).n, c.build(*[4, 5]).n, c.label(), c.label(prefix=say("x")))
    print(c.shared(Derived(5), 3), c.handler(-4), c.maker("7"))
    print(c().me(), c(3).again().n, c().same(Base()), c().same(Derived()))


use(Base)
use(Derived)
print(pick(True).label(say("p")), pick(False).shared(Base(9), 1))
for k in [Base, Derived]:
    print(k.label(), k.__name__, k.build(3).n)
for m in (Other, Third):
    print(m.tag, m.label())
E = (ValueError, KeyError)


def risky(n: int) -> str:
    try:
        if n == 0:
            raise ValueError("v")
        if n == 1:
            raise KeyError("k")
        raise TypeError("t")
    except E as e:
        return "E" + type(e).__name__
    except (TypeError, *E) as e:
        return "T" + type(e).__name__


print(risky(0), risky(1), risky(2))


def star(c: type[Exception]) -> str:
    found = "unmatched"
    try:
        try:
            raise ValueError("v")
        except* c as g:
            found = "star" + str(len(g.exceptions))
    except TypeError:
        found = "group"
    except ValueError:
        found = "left"
    return found


print(star(ValueError), star(KeyError), star(Exception), star(ExceptionGroup))
g = ExceptionGroup("g", [ValueError("a"), KeyError("b")])
c: type[Exception] = ValueError
m, r = g.split(c)
print(m, r, g.subgroup((KeyError, c)))
