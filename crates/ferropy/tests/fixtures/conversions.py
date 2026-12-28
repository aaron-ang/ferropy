class Ints:
    def __init__(self, v: int) -> None:
        self.v = v

    def __int__(self) -> int:
        return self.v


class Flag:
    def __int__(self) -> int:
        return True


class Idx:
    def __index__(self) -> int:
        return 2**1100


class Small:
    def __index__(self) -> int:
        return 3


class Plain:
    pass


class Fl:
    def __float__(self) -> float:
        return 1.5


class Fi:
    def __float__(self) -> float:
        return 7


class Rnd:
    def __round__(self, n: int) -> int:
        return n + 40


class RndOne:
    def __round__(self) -> str:
        return "one"


class Echo:
    def __round__(self, n: int) -> int:
        return n


class Digits:
    def __round__(self, n: int | None = None) -> int:
        return 1 if n is None else n + 1


def nothing() -> None:
    print("evaluated")


class Fallback:
    def __round__(self, n: int | None = 42) -> int | None:
        return n


class Fmt:
    def __format__(self, spec: str) -> str:
        return "<" + spec + ">"


class AnySpec:
    def __format__(self, spec: object) -> str:
        return "any" + str(spec)


class AnySpecSub(AnySpec):
    pass


class OptionalSpec:
    def __format__(self, spec: str | None) -> str:
        return "none" if spec is None else spec


class Both:
    def __format__(self, spec: str) -> str:
        return "B" + spec

    def __repr__(self) -> str:
        return "R"


class Sub(Fmt):
    pass


class Num:
    def __int__(self) -> int:
        return 9


class NumSub(Num):
    def __float__(self) -> float:
        return 0.25


class Opt:
    def __format__(self, spec: str) -> str:
        return "opt" + spec


def show(v: object) -> str:
    return f"{v:>4}"


def maybe(v: Opt | None) -> str:
    return f"{v}"


def conversions() -> None:
    print(int(Ints(4)), int(Flag()), int(Small()))
    print(int(Ints(-2)) + 1)
    try:
        print(float(Idx()))
    except OverflowError:
        print("overflow")
    print(float(Small()), float(Fl()))
    try:
        print(float(Fi()))
    except TypeError:
        print("type error")


def echo() -> RndOne:
    print("object")
    return RndOne()


def rounding() -> None:
    print(round(Rnd(), 2), round(Rnd(), 7))
    print(round(RndOne()))
    print(round(Digits()), round(Digits(), 4), round(Echo(), True))
    print(round(RndOne(), None), round(Fallback(), None))
    print(round(Fallback(), nothing()), round(echo(), nothing()))


def objects() -> list[object]:
    return [AnySpec(), AnySpecSub(), OptionalSpec()]


def formatting() -> None:
    f = Fmt()
    print(f"{f}", f"{f:>5}", f"{f:{'x'}}")
    print(format(f, ""), format(f, "ab"))
    b = Both()
    print(f"{b}", f"{b:z}", str(b), format(b), f"{b!r:>5}")
    print(f"{AnySpec():x}", format(AnySpecSub(), "y"), f"{OptionalSpec():z}")
    for value in objects():
        print(f"{value:w}")
    p = Plain()
    print(format(p, "")[:9])
    try:
        print(f"{p:>5}")
    except TypeError:
        print("format error")


class Failure(Exception):
    def __format__(self, spec: str) -> str:
        return f"<{spec}>"


def failures(first: Exception, last: BaseException) -> None:
    print(f"{first}", f"{first:}", f"{first!s}", f"{last}", f"{last:x}")


def main() -> None:
    conversions()
    rounding()
    formatting()
    print(f"{Sub()}", f"{Sub():x}", format(Sub(), "y"))
    print(int(NumSub()), float(NumSub()), int(Num()))
    failures(Failure("a"), Failure("b"))
    failures(ValueError("a"), Failure("b"))
    print(show(Fmt()), show(3))
    print(maybe(Opt()), maybe(None))
    xs: list[Fmt] = [Fmt(), Sub()]
    for x in xs:
        print(f"{x}", f"{x:!}")


main()
