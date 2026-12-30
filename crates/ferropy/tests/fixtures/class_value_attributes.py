

class A:
    kind = "a"
    count: int = 0

    def __init__(self, n: int) -> None:
        self.n = n

    @classmethod
    def make(cls, n: int) -> "A":
        return cls(n)

    @staticmethod
    def twice(n: int) -> int:
        return n * 2

    def show(self, more: str = "!") -> str:
        return f"A{self.n}{more}"


class B(A):
    kind = "b"

    def show(self, more: str = "?") -> str:
        return f"B{self.n}{more}"

    @staticmethod
    def twice(n: int) -> int:
        return n * 20


def f(c: type[A]) -> None:
    print(c.kind, c.count)
    print(c.make(4).show(), c.twice(3))
    print(isinstance(B(1), c), issubclass(c, A), issubclass(B, c), issubclass(c, (B, str)))


f(A)
f(B)


def tup(x: object, kinds: tuple[type, ...]) -> bool:
    return isinstance(x, kinds)


print(tup(3, (int, str)), tup(A(1), (int, str)), tup(A(1), ()))
KINDS = (A, B)
print(isinstance(A(1), KINDS), issubclass(B, KINDS), isinstance(3, KINDS))
print(isinstance(A, type), isinstance(3, type), issubclass(bool, int), issubclass(A, object))
t = type(A(1))
print(isinstance(A(2), t), isinstance(A(2), (int, t)))


class P:
    count: int = 0
    make: type["P"]


class Q(P):
    count: int = 10


def set_count(c: type[P]) -> None:
    c.count += 1
    c.count = c.count + 5


set_count(P)
set_count(Q)
print(P.count, Q.count)
if len(KINDS) > 0:
    Impl = A
else:
    Impl = B
print(Impl(3).show(), Impl.kind)


def catch(c: type[Exception]) -> None:
    try:
        raise KeyError("x")
    except c:
        print("caught")
    except Exception:
        print("other")


catch(KeyError)
catch(LookupError)
catch(ValueError)
