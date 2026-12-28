import contextlib
import functools
import inspect
import traceback
import types
from collections.abc import Callable, Iterator
from typing import Any, ParamSpec, TypeVar, cast, overload

P = ParamSpec("P")
R = TypeVar("R")
F = TypeVar("F", bound=Callable[..., Any])
registry: dict[str, Any] = {}
kept: list[Any] = []


def traced(f: Callable[P, R]) -> Callable[P, R]:
    @functools.wraps(f)
    def wrapper(*args: P.args, **kwargs: P.kwargs) -> R:
        print("enter", f.__name__, len(args), kwargs)
        try:
            return f(*args, **kwargs)
        finally:
            print("leave", f.__name__)

    return wrapper


def register(name: str) -> Callable[[F], F]:
    print("register", name)

    def add(f: F) -> F:
        registry[name] = f
        return f

    return add


def untyped_register(f):
    registry["untyped"] = f
    return f


def keep(f):
    kept.append(f)
    return f


def reader(f):
    kept.append(f)
    return locals


def never(f):
    return lambda *args: "never"


def number(f):
    return 42


def recoded(f):
    def other(x):
        return x * 100

    f.__code__ = other.__code__
    return f


def defaulted(f):
    f.__defaults__ = (9,)
    return f


def copied(f):
    return types.FunctionType(f.__code__, f.__globals__, "copy", f.__defaults__, f.__closure__)


def callit(f):
    result = f(3)
    return lambda x: (result, f(x))


def boom(f):
    raise LookupError("decorator")


class Meta:
    def __init__(self, f):
        self.f = f
        functools.update_wrapper(self, f)

    def __get__(self, obj, cls):
        return functools.partial(self.f, obj) if obj is not None else self

    def __call__(self, *args):
        return self.f(*args)


@traced
def add(x: int, y: int = 2, *, z: int = 3) -> int:
    return x + y + z


@functools.cache
def fib(n: int) -> int:
    return n if n < 2 else fib(n - 1) + fib(n - 2)


@functools.lru_cache(maxsize=2)
def square(n: int) -> int:
    print("square", n)
    return n * n


@register("typed")
def typed(x: int) -> int:
    return x + 1


@untyped_register
def loose(x: int) -> int:
    return x + 10


@never
def skipped(x: int) -> int:
    return x


@number
def replaced(x: int) -> int:
    return x


@recoded
def recode(x: int) -> int:
    return x + 1


@defaulted
def default(x: int = 1) -> int:
    return x


@copied
def copy(x: int, y: int = 5) -> int:
    return x * y


@traced
@register("both")
def stacked(x: int) -> int:
    return x // 0


@(
    traced
)
def parenthesized(x: int) -> int:
    return x


@(lambda f: f)
def lambdaed(x: int) -> int:
    return x - 1


@functools.singledispatch
def describe(x: object) -> str:
    return "object"


@describe.register
def _(x: int) -> str:
    return f"int {x}"


@describe.register
def _(x: str) -> str:
    return f"str {x}"


@contextlib.contextmanager
def managed(x: int) -> Iterator[int]:
    yield x


@overload
def over(x: int) -> int: ...
@overload
def over(x: str) -> str: ...
def over(x: int | str) -> int | str:
    return x


@keep
def count(n: int) -> int:
    return 0 if n == 0 else count(n - 1) + 1


@keep
def size(xs: list[int]) -> int:
    total = 0
    for x in xs:
        total += x
    xs.append(total)
    return len(xs)


@keep
def flag(b: bool) -> bool:
    return not b


@reader
def selfish(x: int) -> object:
    return selfish()


def lying(f: F) -> F:
    registry["lied"] = f
    return cast(F, locals)


@lying
def lied() -> object:
    inside = 2
    return lied()


@callit
def eager(x: int) -> int:
    return x * 2


try:

    @boom
    def undefined(x: int) -> int:
        return x

except LookupError as e:
    print(e)


@functools.wraps(print)
def renamed(x: int) -> int:
    return x // 0


@functools.cache
def deep(n: int) -> int:
    return 0 if n == 0 else deep(n - 1) + 1


class Tools:
    def __init__(self, base: int) -> None:
        self.base = base

    @functools.cache
    def cached(self, x: int) -> int:
        print("cached", x)
        return self.base + x

    @traced
    def method(self, x: int) -> int:
        return self.base // x

    @staticmethod
    @functools.cache
    def static(x: int) -> int:
        return x * 2

    @classmethod
    @traced
    def make(cls, base: int) -> "Tools":
        return cls(base)

    @functools.cached_property
    def lazy(self) -> int:
        print("lazy")
        return self.base * 3

    @functools.singledispatchmethod
    def show(self, x: object) -> str:
        return "object"

    @show.register
    def _(self, x: int) -> str:
        return f"int {x + self.base}"

    @Meta
    def value(self, k: int) -> int:
        return self.base * k


class Child(Tools):
    @traced
    def __init__(self, base: int) -> None:
        super().__init__(base)
        self.extra = 1

    @traced
    def method(self, x: int) -> int:
        return super().method(x) + self.extra

    @traced
    def __repr__(self) -> str:
        return f"Child({self.base})"


class Owner:
    def __init__(self, n: int) -> None:
        self.n = n

    @keep
    def __eq__(self, other: object) -> bool:
        return isinstance(other, Owner) and self.n == other.n

    @keep
    def __hash__(self) -> int:
        return 1

    @keep
    def __private(self) -> int:
        return self.n + 0

    def show(self) -> int:
        return self.__private()

    @property
    @functools.cache
    def cached(self) -> int:
        return self.n


class Odd:
    @keep
    def __init__(self, n: int) -> None:
        self.n = n


@functools.total_ordering
class Rank:
    def __init__(self, n: int) -> None:
        self.n = n

    @untyped_register
    def __lt__(self, other: "Rank") -> bool:
        return self.n < other.n


@traced
def raising(x: int) -> int:
    try:
        return x // 0
    except ZeroDivisionError as e:
        raise ValueError("bad") from e


@traced
def context(x: int) -> int:
    try:
        return x // 0
    except ZeroDivisionError:
        return stacked(x)


def caller(x: int) -> int:
    return typed(x) + fib(x)


def uses_loose(x: int) -> int:
    return loose(x) + 1


def report(call: Callable[[], object]) -> None:
    try:
        call()
    except Exception as error:
        print("".join(traceback.format_exception(error)))
        print([(f.f_code.co_qualname, n) for f, n in traceback.walk_tb(error.__traceback__)])


def show(call: Callable[[], object]) -> None:
    try:
        print(call())
    except Exception as error:
        print(type(error).__name__, error)


print(add(1), add(1, z=5), add(y=1, x=2))
print(fib(80), fib.cache_info())
print(square(3), square(3), square(4), square(5), square(3), square.cache_info())
print(typed(1), loose(1), skipped(1), replaced, recode(2), default(), copy(3), copy.__name__)
print(parenthesized(1), lambdaed(1), describe(1.5), describe(3), describe("x"))
with managed(3) as value:
    print(value)
print(over(1), over("a"))
print(registry["typed"](5), registry["untyped"] is not loose, registry["both"].__name__)
print(add.__wrapped__(1), add.__wrapped__.__qualname__, add.__name__, fib.__wrapped__.__name__)
print(inspect.signature(eager))
print(selfish is locals, count(50), eager(4))
show(lambda: selfish(1))
show(lambda: sorted(registry["lied"]()))
show(lambda: size([1, 2]))
show(lambda: size((1, 2)))
show(lambda: size("ab"))
show(lambda: flag(3))
show(lambda: deep(300))
show(lambda: undefined(1))
print(Rank(1) < Rank(2), Rank(1) >= Rank(2))
t = Tools(10)
print(t.cached(1), t.cached(1), t.method(3), Tools.static(4), Tools.make(7).base, t.lazy, t.lazy)
print(t.show("a"), t.show(1), t.value(3), Tools.value(t, 5))
c = Child(20)
print(c, c.method(7))
o = Owner(4)
print(o == Owner(4), o != Owner(4), o.show(), o.cached, hash(o))
print(Owner.__eq__.__name__, Odd(2).n)
print(caller(5), uses_loose(4))
report(lambda: stacked(1))
report(lambda: raising(1))
report(lambda: context(1))
report(lambda: t.method(0))
report(lambda: c.method(0))
report(lambda: add("a"))
report(lambda: add.__wrapped__())
report(lambda: square([]))
report(lambda: fib("a"))
report(lambda: renamed(1))
typed = lambda x: -x
print(caller(5))
add.__wrapped__.__defaults__ = (100,)
print(add(1))
stacked(3)
