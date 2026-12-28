from typing import Generic, TypeVar, overload

T = TypeVar("T")


class Bag(Generic[T]):
    def __init__(self, x: T) -> None:
        self.x = x

    def __getitem__(self, i: int) -> T:
        return self.x

    def __setitem__(self, i: int, v: T) -> None:
        self.x = v

    def __contains__(self, v: T) -> bool:
        return v == self.x

    def __add__(self, v: T) -> T:
        return v

    def __neg__(self) -> T:
        return self.x

    def __pos__(self) -> T | None:
        return None

    def __lt__(self, o: T) -> bool:
        return self.x == o


class Ints(Bag[int]):
    def __getitem__(self, i: int) -> int:
        return self.x + i

    def __setitem__(self, i: int, v: int) -> None:
        self.x = v + 100

    def __contains__(self, v: int) -> bool:
        return v > 5

    def __add__(self, v: int) -> bool:
        return v > 1

    def __neg__(self) -> int:
        return -self.x


class Strs(Bag[str]):
    def __getitem__(self, i: int) -> str:
        return self.x + "s"

    def __contains__(self, v: str) -> bool:
        return v + "s" == "as"

    def __add__(self, v: str) -> str:
        return v + self.x

    def __neg__(self) -> str:
        return "neg"


def store(b: Bag[T], v: T) -> T:
    b[0] = v
    print(v in b)
    return b[0]


def ints(b: Bag[int]) -> int:
    b[1] += 5
    return b[2] + (b + 7) + -b


def strs(b: Bag[str]) -> str:
    b[1] = b[0] + "?"
    return b[2] + (b + "7") + -b


print(
    store(Ints(3), 4), store(Strs("q"), "a"), store(Bag(2.5), 1.5), store(Bag([1]), [2])
)
print(ints(Ints(3)), ints(Bag(3)), strs(Strs("q")), strs(Bag("k")))
print(+Bag(1), +Ints(2), Bag(1) < 1, Ints(1) < 2)
z = +Bag(3)
if z is not None:
    print(z + 1)
x: Bag[bool] = Bag(True)
print(x[0], x + False, True in x)
x[0] &= False
print(x[0])


class Total(Generic[T]):
    def __init__(self, v: T) -> None:
        self.v = v

    @overload
    def __add__(self, o: T) -> T: ...
    @overload
    def __add__(self, o: None) -> None: ...
    def __add__(self, o: T | None) -> T | None:
        return o

    def __sub__(self, o: T) -> T:
        return o

    def __isub__(self, o: T) -> "Total[T]":
        self.v = o
        return self


class Texts(Total[str]):
    def __isub__(self, o: str) -> "Texts":
        self.v = o + "!"
        return self


def replace(total: Total[str]) -> str:
    total -= "b"
    return total.v


total = Total(1)
total -= 2
print(total.v, total + 2, total + None, total - 5)
print(replace(Total("a")), replace(Texts("a")))
