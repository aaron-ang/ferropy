from typing import Callable, Generic, TypeVar

T = TypeVar("T")
registry: dict[str, type["Plugin"]] = {}
log: list[str] = []


def note(text: str) -> str:
    log.append(text)
    print("note", text)
    return text


class Plugin:
    kind = "plain"

    def __init_subclass__(
        cls, name: str | None = None, /, *, level: int = 1, **rest: object
    ) -> None:
        super().__init_subclass__()
        registry[name or cls.__name__] = cls
        print(cls.__name__, name, level, sorted(rest), cls.kind)

    def run(self) -> str:
        return "base"


class First(Plugin, level=len(log) + 2):
    kind = note("body")

    def run(self) -> str:
        return "first"


class Second(First, extra=[note("x")], level=len(note("y")), other=None):
    pass


class Third(Second):
    def __init_subclass__(cls, level: int = 0, **kwargs: object) -> None:
        print("third before", cls.__name__, sorted(kwargs))
        super().__init_subclass__("third", level=level, **kwargs)
        print("third after")


class Fourth(Third, more="four", level=9):
    kind = "fourth"


for key, plugin in registry.items():
    print(key, plugin.__name__, plugin().run())


class Loose:
    def __init_subclass__(cls, **kwargs: object) -> None:
        super().__init_subclass__(**kwargs)
        print("loose", cls.__name__)


class Fine(Loose):
    pass


class Mixin:
    def __init_subclass__(cls, tag: str = "none", **kwargs: object) -> None:
        super().__init_subclass__(**kwargs)
        print("mixin", cls.__name__, tag)


class Both(Mixin, Loose, tag="t"):
    pass


class Box(Loose, Generic[T]):
    pass


class IntBox(Box[int]):
    pass


class Problem(Exception):
    codes: list[int] = []

    def __init_subclass__(cls, code: int) -> None:
        super().__init_subclass__()
        cls.codes.append(code)


class NotFound(Problem, code=404):
    pass


print(Problem.codes, NotFound("x").args)


class Explicit:
    @classmethod
    def __init_subclass__(cls) -> None:
        print("explicit", cls.__name__)


class UsesExplicit(Explicit):
    pass


class Hook:
    def __init_subclass__(cls, call: Callable[[int], int]) -> None:
        print("call", call(3))


def double(n: int) -> int:
    return n * 2


class Doubled(Hook, call=double):
    pass


class D:
    def __init_subclass__(cls, a: int, b: float = 0.5, *, c: int | str = 3) -> None:
        print(cls.__name__, a, b, c)


def f(n: int) -> int:
    print("f", n)
    return n


class E(D, c=f(1), a=f(2), b=f(3)):
    x = f(4)


class G(D, a=f(5)):
    x = 1


total = 0


class H:
    def __init_subclass__(cls, n: int) -> None:
        global total
        total += n


class I(H, n=total + 1):
    seen = total


class J(H, n=total + 5):
    seen = total


print(total, I.seen, J.seen)
limit: int | None = 3


class K:
    def __init_subclass__(cls) -> None:
        global limit
        limit = None


class L(K):
    pass


print(limit)


class M:
    count = 0

    def __init_subclass__(cls) -> None:
        M.count += 1
        print(cls.count)


class N(M):
    pass


print(M.count)
