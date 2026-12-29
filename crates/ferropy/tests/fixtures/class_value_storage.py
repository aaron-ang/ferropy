from typing import TypeVar

T = TypeVar("T")


class A:
    def __init__(self, n: int = 1) -> None:
        self.n = n

    @classmethod
    def own(cls) -> "type[A]":
        return cls

    @classmethod
    def many(cls) -> "list[A]":
        return [cls(i) for i in range(2)] + list(map(cls, [5, 6]))

    @classmethod
    def later(cls) -> int:
        make = lambda: cls(8)
        return make().n


class B(A):
    pass


class Registry:
    kinds: dict[str, type[A]] = {}
    default: type[A] = A

    def __init__(self, extra: type[A]) -> None:
        self.extra = extra

    def add(self, name: str, kind: type[A]) -> None:
        self.kinds[name] = kind

    def make(self, name: str) -> A:
        return self.kinds[name](3)

    def fallback(self) -> A:
        return self.default(4)

    def more(self) -> A:
        return self.extra(5)


r = Registry(B)
r.add("a", A)
r.add("b", B)
print(type(r.make("a")).__name__, type(r.make("b")).__name__, type(r.fallback()).__name__, type(r.more()).__name__)
names: dict[type, str] = {int: "i", str: "s", A: "a", B: "b"}
for v in (1, "x", A(), B()):
    print(names[type(v)], names.get(type(v)))
seen = {A, B, A}
print(len(seen), A in seen, int in names)
print({type(x) for x in [1, 2, 3]} == {int})
print([k.__name__ for k in sorted([B, A], key=lambda c: c.__name__)])


def maybe(c: type[A] | None = None) -> str:
    if c is None:
        return "none"
    return c.__name__ + str(c().n)


print(maybe(), maybe(A), maybe(B))


def narrow(x: type[A] | int) -> str:
    if isinstance(x, type):
        return "class " + x.__name__
    return "int " + str(x + 1)


print(narrow(B), narrow(3))


def same(x: T) -> T:
    return x


print(same(A)(7).n, same(B) is B, A.own() is A, B.own() is B, [x.n for x in B.many()], B.later())


def create(kind: type[T]) -> T:
    return kind()


print(create(A).n, create(int), create(str) == "", type(create(B)).__name__)


def outer(c: type[A]) -> int:
    def inner() -> A:
        return c(12)

    return inner().n


print(outer(B))


def m(x: object) -> str:
    match x:
        case A():
            return "obj"
        case type():
            return "cls"
        case _:
            return "?"


print(m(A()), m(A), m(3))
print(f"{A}", str(int), repr(ValueError), bool(A), A == B, A != B, hash(A) == hash(A))
x: object = A
print(x is A, x == B, x)
o: list[object] = [A, int, 3]
print(o, A in o, o.index(int))
print(isinstance(A(), (B, A)), type(None), type(A), type(3.5))
