class Loud:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)


class A:
    kind = "a"
    count: int | None = None
    ratio: float = 1.5

    def __init__(self, x: int) -> None:
        self.x = x
        self.items: list[int] = [1]
        self._size = 3

    def visit_one(self) -> int:
        return self.x

    @property
    def size(self) -> int:
        return self._size

    @size.setter
    def size(self, value: int) -> None:
        print("set size", value)
        self._size = value

    @size.deleter
    def size(self) -> None:
        print("delete size")

    @property
    def fixed(self) -> int:
        if self.x > 100:
            raise AttributeError("too big")
        if self.x < 0:
            raise ValueError("negative")
        return 1


class B(A):
    def __init__(self) -> None:
        super().__init__(7)
        self.own = "own"


class S:
    __slots__ = ("y", "z")

    def __init__(self) -> None:
        self.y = 1


class Empty:
    pass


def attempt(a: A | S | Empty, name: str, value: object) -> None:
    try:
        setattr(a, name, value)
        print("set", name, hasattr(a, name))
    except AttributeError:
        print("no", name)
    try:
        delattr(a, name)
        print("deleted", name, hasattr(a, name))
    except AttributeError:
        print("cannot delete", name)


a = A(1)
setattr(a, "x", 2)
print(a.x, a.visit_one())
setattr(a, "x", True)
print(a.x)
setattr(a, "ratio", 3)
print(a.ratio, A.ratio)
delattr(a, "ratio")
print(a.ratio)
setattr(a, "count", 4)
print(a.count)
setattr(a, "size", 9)
print(a.size)
delattr(a, "size")
setattr(a, "new", 3)
print(hasattr(a, "new"), hasattr(a, "zz"), hasattr(a, "x"), hasattr(a, "visit_one"))
print(hasattr(a, "__eq__"), hasattr(a, "__len__"), hasattr(a, "size"), hasattr(a, "kind"))
if hasattr(a, "new"):
    print(a.new)
delattr(a, "new")
print(hasattr(a, "new"))
for n in ("p", "q", "p"):
    setattr(a, n, Loud(n))
print("loud")
delattr(a, "q")
for obj in (A(1), B(), S(), Empty()):
    for n, v in (("x", 5), ("kind", "k"), ("size", 8), ("fixed", 1), ("own", "o"), ("y", 1), ("z", 2), ("w", [1])):
        attempt(obj, n, v)
b: A = B()
setattr(b, "own", "changed")
print(hasattr(b, "own"), hasattr(b, "nope"))
print(B().own)
big = A(101)
print(hasattr(big, "fixed"))
setattr(big, "x", -1)
try:
    print(hasattr(big, "fixed"))
except ValueError as error:
    print("raised", error)
one = 1
text = "s"
nothing = None
items = [1]
table = {"a": 1}
pair = (1, 2)
for index in range(6):
    try:
        if index == 0:
            setattr(one, "x", 1)
        elif index == 1:
            setattr(text, "x", 1)
        elif index == 2:
            setattr(nothing, "x", 1)
        elif index == 3:
            setattr(items, "x", 1)
        elif index == 4:
            delattr(table, "x")
        else:
            setattr(pair, "x" + text, 1)
    except AttributeError:
        print("builtin", index)
print(setattr(a, "x", 1), delattr(a, "p"))


def order(tag: str) -> str:
    print("eval", tag)
    return tag


setattr(A(0), order("n"), order("v"))
