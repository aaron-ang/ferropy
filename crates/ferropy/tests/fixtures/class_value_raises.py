class Loud(Exception):
    def __init__(self) -> None:
        super().__init__("loud")
        print("built", type(self).__name__)


class Quiet(Loud):
    pass


def read(kinds: list[type[Loud]], n: int) -> list[type[Loud]]:
    print("read", n)
    return kinds


def show(n: int, kinds: list[type[Loud]]) -> None:
    raised = kinds[0]
    cause = Quiet
    try:
        if n == 0:
            raise read(kinds, 0)[0] from read(kinds, 1)[1]
        if n == 1:
            raise Loud from read(kinds, 1)[1]
        if n == 2:
            raise Loud() from read(kinds, 1)[1]
        if n == 3:
            raise raised from cause
        if n == 4:
            raise raised from None
        if n == 5:
            raise read(kinds, 0)[0] from ValueError
        if n == 6:
            raise ValueError from read(kinds, 0)[0]
        if n == 7:
            raise read(kinds, 0)[0] from Loud()
        if n == 8:
            raise read(kinds, 0)[0] from ValueError("v")
        raise read(kinds, 0)[0] from read(kinds, 1)[7]
    except Exception as e:
        print(n, repr(e), repr(e.__cause__))


for n in range(10):
    show(n, [Loud, Quiet])


def cause(kinds: list[type[Exception]]) -> Exception:
    print("cause")
    kinds[0] = TypeError
    return RuntimeError("c")


held: list[type[Exception]] = [ValueError]
try:
    raise held[0] from cause(held)
except Exception as e:
    print(type(e), repr(e.__cause__))
