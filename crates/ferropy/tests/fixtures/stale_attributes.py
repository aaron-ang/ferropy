from typing import Generic, TypeVar

T = TypeVar("T")


class V:
    def __init__(self) -> None:
        self.v: int | str = 1
        self.o: int | None = 1
        self.calls = 0
        self.items: list[int] | list[str] = [1]

    @property
    def p(self) -> int | str:
        self.calls += 1
        return 1 if self.calls == 1 else "p"


class Alt(Generic[T]):
    def __init__(self, a: T, b: T) -> None:
        self.a = a
        self.b = b

    def __getitem__(self, key: int) -> T:
        self.a, self.b = self.b, self.a
        return self.b


def change(x: V) -> None:
    x.v = "c"
    x.o = None
    x.items = ["s"]


def assigned(x: V) -> None:
    x.v = 5
    change(x)
    print(x.v * 2)


def tested(x: V) -> None:
    if isinstance(x.v, int):
        change(x)
        print(x.v * 2)


def optional(x: V) -> None:
    if x.o is not None:
        change(x)
        try:
            print(x.o * 2)
        except TypeError:
            print("TypeError")


def returned(x: V) -> int:
    x.v = 5
    change(x)
    return x.v


def flows(x: V) -> None:
    x.v = 5
    change(x)
    y = x.v
    print(y * 2)


def compared(x: V) -> None:
    if isinstance(x.v, int):
        change(x)
        try:
            print(x.v < 2)
        except TypeError:
            print("TypeError")


def prop(x: V) -> None:
    if isinstance(x.p, int):
        print(x.p * 2)


def item(x: Alt[int | str]) -> None:
    if isinstance(x[0], int):
        print(x[0] * 2)


def chained(x: list[V]) -> None:
    if isinstance(x[0].v, int):
        change(x[0])
        print(x[0].v * 2)


def plain(xs: list[int | str], ds: dict[str, int | str]) -> None:
    if isinstance(xs[0], int):
        xs.reverse()
        print(xs[0] * 2)
    ds["a"] = 5
    ds.update({"a": "z"})
    print(ds["a"] * 2)


def held(x: V) -> None:
    x.items = [2]
    change(x)
    print(x.items[0] * 2)


def summed(x: V) -> None:
    total = 0
    x.v = 5
    change(x)
    n = x.v
    for i in range(4):
        total += i
    try:
        print(total + n)
    except TypeError:
        print("TypeError", total)


assigned(V())
tested(V())
optional(V())
print(returned(V()))
flows(V())
compared(V())
prop(V())
item(Alt(1, "b"))
chained([V()])
plain([1, "r"], {})
held(V())
summed(V())
