# Functions that end in a loop or a condition. CPython gives the `None` that
# they return the position of the iterable or the condition.
class Methods:
    def items(self) -> None:
        for x in ("a", "b"):
            try:
                print(x)
            except ValueError:
                print("v")

    def member(self, x: int) -> None:
        if x in {1, 2}:
            print("member")


def tuples() -> None:
    for x in ("a", "b"):
        print(x)


def text() -> None:
    for x in "ab":
        print(x)


def data() -> None:
    for x in b"ab":
        print(x)


def joined(a: list[int], b: list[int]) -> None:
    for x in a + b:
        print(x)


def item(rows: list[list[int]]) -> None:
    for x in rows[0]:
        print(x)


def formatted(n: int) -> None:
    for x in f"{n}ab":
        print(x)


def listed() -> None:
    for x in [1, 2, 3]:
        print(x)


def sets() -> None:
    for x in {7}:
        print(x)


def tests(xs: list[int]) -> None:
    if xs[0]:
        print("true")


def negative(xs: list[int]) -> None:
    if -xs[0]:
        print("negative")


def sums(a: int, b: int) -> None:
    if a + b:
        print("sum")


def repeats(xs: list[int]) -> None:
    while xs[0]:
        print("while", xs[0])
        xs[0] -= 1


def nested() -> None:
    for x in (1, 2):
        for y in ("p", "q"):
            print(x, y)


def broken() -> None:
    for x in (1, 2, 3):
        try:
            if x == 2:
                break
            print(x)
        finally:
            print("finally")


def returned() -> int | None:
    for x in (1, 2, 3):
        try:
            if x == 2:
                return x
        except ValueError:
            print("v")
        else:
            print("else")


def tried() -> None:
    try:
        for x in (1, 2):
            print(x)
    finally:
        for y in (3, 4):
            print(y)


def otherwise() -> None:
    for x in (1, 2):
        print(x)
    else:
        print("else")


tuples()
text()
data()
joined([1], [2])
item([[1, 2]])
formatted(3)
listed()
sets()
tests([1])
negative([1])
sums(1, 2)
repeats([2])
Methods().items()
Methods().member(2)
nested()
broken()
print(returned())
tried()
otherwise()
for z in ("m", "n"):
    print(z)
