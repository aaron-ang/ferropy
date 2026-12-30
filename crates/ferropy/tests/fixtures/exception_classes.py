class AppError(Exception):
    pass


class Coded(AppError):
    def __init__(self, code: int, note: str = "none") -> None:
        super().__init__(f"{note}:{code}")
        self.code = code


class Bare(ValueError):
    level = 1

    def __init__(self, first: int, *rest: int, key: str = "k") -> None:
        self.first = first
        self.key = key

    @property
    def total(self) -> int:
        return self.first + self.level

    @classmethod
    def of(cls, text: str) -> "Bare":
        return cls(len(text), key=text)


class Deeper(Bare):
    level = 5


class Explicit(Exception):
    def __init__(self, x: int) -> None:
        Exception.__init__(self, x, x + 1)


class Again(Explicit):
    def __init__(self) -> None:
        Explicit.__init__(self, 5)
        self.args = (*self.args, "more")


class Missing(KeyError):
    pass


class Spread(ArithmeticError):
    def __init__(self, *values: int) -> None:
        super().__init__(*values, 7)


class SpreadKey(Spread, KeyError):
    pass


class Greeter:
    def hello(self) -> str:
        return "hello"


class Mixed(Greeter, AppError, ValueError):
    pass


class Disk(OSError):
    def __init__(self, size: int) -> None:
        self.size = size


class Module(ImportError):
    pass


def show(error: BaseException) -> None:
    print(str(error), repr(error), error.args)


show(AppError())
show(AppError("one"))
show(AppError("one", 2))
show(AppError([1, 2], {"a": (1,)}, None, True, 1.5, b"x"))
show(AppError("it's"))
show(AppError(AppError("inner")))
show(AppError(10**20))
show(Coded(4))
show(Coded(code=4, note="n"))
show(Bare(1))
show(Bare(1, 2, 3))
show(Bare(first=1, key="z"))
numbers = [1, 2, 3]
show(Bare(*numbers))
show(Bare(9, *numbers, key="q"))
show(Bare.of("text"))
show(Deeper.of("text"))
print(Bare(1).total, Deeper(1).total, Deeper(2, key="d").key)
show(Explicit(1))
show(Again())
show(Missing("k"))
show(Spread(1, 2))
show(SpreadKey(3))
show(SpreadKey())
show(Mixed("m", 1))
show(Disk(1))
show(Module("m"))
show(Module("m", "n"))
show(KeyError("k"))
show(KeyError(("k", 1)))
show(SyntaxError("s"))
show(OSError("o"))
show(Exception(*numbers, [1]))


def build(first: str, second: str) -> AppError:
    error = AppError(first, second + first)
    print(first)
    return error


show(build("x", "y"))


class Pair(Exception):
    def __init__(self, left: str, right: str) -> None:
        self.left = left


def pair(left: str, right: str) -> Pair:
    return Pair(left, right + left)


show(pair("a", "b"))
print(pair("a", "b").left)


def fail(kind: int) -> int:
    if kind == 0:
        raise AppError
    if kind == 1:
        raise AppError("one")
    if kind == 2:
        raise Coded(4, "two")
    if kind == 3:
        raise Bare(3)
    if kind == 4:
        raise Mixed("four", 4)
    if kind == 5:
        raise KeyError("five")
    if kind == 6:
        raise Missing(6)
    if kind == 7:
        raise SystemExit(7)
    return kind


for kind in range(9):
    try:
        print(fail(kind))
    except Coded as error:
        print("coded", error, error.code)
    except (Mixed, Bare) as error:
        print("tuple", error, repr(error), isinstance(error, Greeter))
        if isinstance(error, Bare):
            print(error.first)
        else:
            print(error.hello())
    except AppError as error:
        print("app", error, f"{error!r} {error} {error!s:>5}|")
    except LookupError as error:
        print("lookup", error, isinstance(error, Missing))
    except SystemExit as error:
        print("exit", error.code)
        error.code = "bye"
        print(error.code, error.args)
    finally:
        print("done", kind)

kept: list[Exception] = []
for kind in range(7):
    try:
        fail(kind)
    except Exception as error:
        kept.append(error)
print(kept, (kept[0], 1), {"a": kept[1]})
for item in kept:
    print(isinstance(item, AppError), isinstance(item, (ValueError, LookupError)))

one = AppError(1)
two = AppError(1)
print(one == two, one != two, one == one, one is two, one in [two], one in {one})
print({one: 1}[one], len({one, two}))


def describe(error: Exception) -> str:
    if isinstance(error, Deeper):
        return f"deeper {error.first}"
    if isinstance(error, Bare):
        return f"bare {error.first}"
    if isinstance(error, (KeyError, IndexError)):
        return f"lookup {len(error.args)}"
    return "other"


print([describe(e) for e in [Bare(1), Deeper(2), KeyError(1, 2), AppError()]])

try:
    text = f"{AppError('x'):>5}"
except TypeError:
    print("no format spec")

loop = AppError(1)
loop.args = (loop,)
for text in ("str", "repr"):
    try:
        print(str(loop) if text == "str" else repr(loop))
    except RuntimeError as error:
        print(repr(error)[:14])
loop.args = ()


class Quit(SystemExit):
    def __init__(self) -> None:
        self.code = 3


show(Quit())


class Base(Exception):
    def __init__(self, data: bytes) -> None:
        Exception.__init__(self, data, 1)


class Plain(Exception):
    pass


class Both(Base, Plain, SystemExit):
    pass


show(Base(b"q"))
show(Both(b"q"))
show(Plain(b"z", 1))
show(Plain(b"z"))
print(Quit().code, SystemExit("text").code, SystemExit().code)
raise Quit
