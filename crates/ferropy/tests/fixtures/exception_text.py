class Shown(Exception):
    def __init__(self, n: int) -> None:
        super().__init__(n, "x")
        self.n = n

    def __str__(self) -> str:
        return f"shown {self.n}"


class Both(ValueError):
    def __str__(self) -> str:
        return "both " + super().__str__()

    def __repr__(self) -> str:
        return "<" + super().__repr__() + ">"


class OnlyRepr(Exception):
    def __repr__(self) -> str:
        return "only"


class Mixin:
    def __str__(self) -> str:
        return "mixin"

    def __repr__(self) -> str:
        return "mixin repr"


class After(ValueError, Mixin):
    pass


class Before(Mixin, ValueError):
    pass


class Missing(KeyError):
    def __str__(self) -> str:
        return "missing " + super().__str__()


class Child(Both):
    pass


errors: list[Exception] = [Shown(3), Both("b"), OnlyRepr("o"), After("a"), Before("c"), Missing("k"), Child(4)]
for e in errors:
    print(e, repr(e), [e], f"{e!r} {e}", str(e))
print(ValueError(Both("inner")), repr(ValueError(Both("inner"))))
print(ValueError(ValueError(Shown(1))), repr(ValueError(OnlyRepr())))
print(KeyError(Both("k")), Both(Both("n")))
print(Both.__str__(Child("q")), After("z").__str__(), After("z").__repr__(), After.__str__(After("w")))


def f(x: int) -> int:
    if x > 1:
        raise Shown(x)
    return x


try:
    f(2)
except Shown as error:
    print("caught", error, repr(error))
try:
    raise Both("t") from OnlyRepr("c")
except ValueError as error:
    print(error, repr(error), repr(error.__cause__))
deep: Exception = Both("bottom")
for _ in range(50):
    deep = ValueError(deep)
print(str(deep) == "both bottom", len(repr(deep)))
