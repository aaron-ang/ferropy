import functools
import traceback
from collections.abc import Callable
from typing import cast


def first[T](xs: list[T]) -> T:
    return xs[0]


def param[T](x: T) -> object:
    return T


def annotated[T](x: T) -> T:
    y: T = x
    return y


def many[T: int, *Ts, **P](x: T, y: int = 2, *, z: int = 3) -> tuple[object, ...]:
    return (T, Ts, P, x + y + z)


def bounded[N: (int, float)](x: N, y: N) -> N:
    return x + y


def convert[T](x: object, kind: type[T]) -> T:
    return cast(T, x)


def fails[T](x: T, d: int) -> object:
    a: T = x
    print(T, a)
    return d // 0


def T[U](x: U) -> object:
    return (U, T.__qualname__)


def odd[odd](x: odd) -> object:
    return x


@functools.cache
def cached[T](x: T) -> tuple[object, T]:
    return (T, x)


def shadow[T](x: T) -> object:
    for T in [1, 2]:
        pass
    return T


class Box[T]:
    count = 0

    def __init__(self, item: T) -> None:
        self.item = item

    def kind(self) -> object:
        return T

    def get(self) -> T:
        value: T = self.item
        return value

    def both[U](self, other: U) -> tuple[object, object, object]:
        return (T, U, __class__)

    def inner[T](self, other: T) -> object:
        return T

    def boom(self, d: int) -> object:
        print(T)
        return d // 0

    @classmethod
    def make(cls, item: T) -> "Box[T]":
        return cls(item)

    @staticmethod
    def static(x: T) -> object:
        return T

    @property
    def prop(self) -> object:
        return T

    def __private(self) -> object:
        return T

    def show(self) -> object:
        return self.__private()

    def __repr__(self) -> str:
        return f"Box({self.item!r})"


class Child[A, z](Box[A]):
    def __init__(self, item: A, extra: z) -> None:
        super().__init__(item)
        self.extra = extra

    def kind(self) -> object:
        return (super().kind(), A, z, __class__)

    def only(self) -> object:
        return super().get()

    def annotated(self, x: A) -> object:
        y: A = x
        return (super().get(), y, __class__.__name__)

    def boom(self, d: int) -> object:
        return super().boom(d)


class Lower[Hidden]:
    def name(self) -> str:
        return __class__.__name__

    def read(self, x: Hidden) -> object:
        y: Hidden = x
        return __class__


def untyped(x):
    return x


def report(f, *args) -> None:
    try:
        f(*args)
    except Exception as error:
        print("".join(traceback.format_exception(error)))
        tb = error.__traceback__
        while tb:
            print(tb.tb_frame.f_code.co_qualname, sorted(map(str, tb.tb_frame.f_locals)))
            tb = tb.tb_next


print(first([1, 2]), first(["a"]), param(1), param(1) is param.__type_params__[0])
print(annotated("x"), many(1), many(1, z=9), bounded(1, 2), bounded(1.5, 2.0), convert("a", str))
print(T(1), T(1)[0] is T.__type_params__[0], odd(3), cached(1), shadow(1))
print(first.__annotations__, many.__type_params__, param.__qualname__)
b = Box(1)
print(b, b.kind(), b.kind() is Box.__type_params__[0], b.get(), b.both(2), b.inner(1), b.inner(1) is b.kind())
print(Box.make(4), Box.static(1), b.prop, b.show(), Box[int](5), Box[int](5).__orig_class__)
c = Child("i", 2)
print(c, c.kind(), c.only(), c.annotated(1), c.extra)
print(Lower().name(), Lower().read(1))
report(fails, 1, 2)
report(b.boom, 1)
report(c.boom, 1)
report(first, [])
report(first)
report(many, "a")
param.__closure__[0].cell_contents = "changed"
print(param(1))
del param.__closure__[0].cell_contents
report(param, 1)
del Box.both.__closure__[0].cell_contents
report(b.both, 1)
report(Lower.read, 1, 2)
Lower.read.__closure__[-1].cell_contents = 7
print(Lower().read(1))
