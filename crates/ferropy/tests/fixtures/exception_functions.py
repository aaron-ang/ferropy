from collections.abc import Callable


def double(n: int) -> int:
    return n * 2


class Failure(Exception):
    retry: Callable[[int], int]

    def __init__(self, message: str, retry: Callable[[int], int]) -> None:
        super().__init__(message)
        self.retry = retry


class Kept(Exception):
    def __init__(self, handler: Callable[[int], int], n: int) -> None:
        self.handler = handler
        self.n = n


class Plain(ValueError):
    pass


def triple(n: int) -> int:
    return n * 3


def run(n: int) -> int:
    try:
        if n == 0:
            raise Failure("no", double)
        if n == 1:
            raise Failure("lam", triple)
        if n == 2:
            raise Kept(double, 5)
        raise Plain("p", n)
    except Failure as e:
        print(str(e), len(e.args))
        return e.retry(10)
    except Kept as k:
        print(len(k.args))
        f = k.handler
        return f(k.n)


for i in range(4):
    try:
        print(run(i))
    except Plain as p:
        print(p, p.args)

make: Callable[[str], str] = lambda s: s + s
errors: list[Exception] = [Failure("a", double), Plain("b"), ValueError(make("c"))]
for e in errors:
    print(len(e.args))
    if isinstance(e, Failure):
        print(e.retry(3))


def guard(action: Callable[[], None]) -> str:
    try:
        action()
    except Failure as e:
        return "failure " + str(e)
    except (ValueError, KeyError) as e:
        return repr(e)
    return "fine"


def boom() -> None:
    raise Plain("x")


def key() -> None:
    raise KeyError("k")


table: dict[str, Callable[[], None]] = {"boom": boom, "key": key, "ok": lambda: None}
for name, action in table.items():
    print(name, guard(action))


def wrap(e: Exception) -> Callable[[], str]:
    return lambda: str(e)


print(wrap(Plain("later"))())


def reraise() -> None:
    try:
        raise Failure("orig", double)
    except Failure as e:
        raise Plain(str(e)) from e


try:
    reraise()
except Plain as e:
    print(e, repr(e.__cause__)[:7] if e.__cause__ is not None else "")
f = double
v = ValueError(f)
print(len(v.args), len(ValueError(lambda: 1).args))
h: Callable[[int], int] | None = None
try:
    raise Failure("z", double)
except Failure as e:
    h = e.retry
if h is not None:
    print(h(21))
