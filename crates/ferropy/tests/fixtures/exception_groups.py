from collections.abc import Callable


class Shown(Exception):
    def __init__(self, code: int) -> None:
        super().__init__(code)
        self.code = code

    def __str__(self) -> str:
        return f"shown {self.code}"


class Described(ValueError):
    def __repr__(self) -> str:
        return "<described>"


class Same(Exception):
    def __init__(self, key: int) -> None:
        super().__init__(key)
        self.key = key

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Same) and self.key == other.key

    def __hash__(self) -> int:
        return hash(self.key)


class Fails(Exception):
    def __repr__(self) -> str:
        raise KeyError("repr")


def make() -> ExceptionGroup[Exception]:
    return ExceptionGroup("g", [Shown(1), Described("d"), ExceptionGroup("n", [Same(1), Same(1), Shown(2)])])


def texts() -> None:
    g = make()
    print(g, repr(g), f"{g} {g!r}", [g], g.args)
    print(g.split(Shown), g.subgroup(Described), g.subgroup(Same))
    try:
        print(repr(ExceptionGroup("f", [Fails()])))
    except KeyError as e:
        print("raised", e)
    print(str(ExceptionGroup("f", [Fails()])))


def stars() -> None:
    try:
        raise make()
    except* Shown as e:
        print(repr(e), [str(x) for x in e.exceptions])
        raise
    except* Described as e:
        print(repr(e))
    except* Same as e:
        for x in e.exceptions:
            print(repr(x))
        raise Shown(9)


def same() -> None:
    a = Same(1)
    b = Same(1)
    group = ExceptionGroup("s", [a, b, ValueError(1)])
    print(a == b, len({a, b}), group.exceptions[0] is a, group.exceptions[1] is a)
    try:
        raise group
    except* Same as e:
        print(repr(e))
        raise ExceptionGroup("again", [b])
    except* ValueError:
        raise


class Nested(Exception):
    def __init__(self, inner: ExceptionGroup[Exception]) -> None:
        super().__init__("nested")
        self.inner = inner

    def __repr__(self) -> str:
        return f"Nested({self.inner!r})"

    def __str__(self) -> str:
        return f"[{self.inner}]"


def nested() -> None:
    g = ExceptionGroup("o", [Nested(make()), ValueError([make()])])
    print(repr(g), g)
    raise g


def run(f: Callable[[], None]) -> None:
    try:
        f()
    except ExceptionGroup as e:
        print("caught", repr(e), e)
    except Exception as e:
        print("other", repr(e))


for f in [texts, stars, same, nested]:
    run(f)
