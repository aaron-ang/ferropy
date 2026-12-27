# Native functions that rebind variables in the blocks that handle an
# exception, whose traceback holds the variables too.
import sys


class Noisy:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("drop", self.name)


def fail() -> None:
    raise ValueError("no")


def clause() -> None:
    zed = Noisy("zed")
    abc = Noisy("abc")
    try:
        fail()
    except ValueError:
        abc = Noisy("new abc")
        print("abc")
        zed = Noisy("new zed")
        print("zed")
    print("end")


def cleanup(failing: bool) -> None:
    abc = Noisy("abc")
    try:
        if failing:
            fail()
    finally:
        abc = Noisy("new abc")
        print("cleanup")


def swapped() -> None:
    zed, abc = Noisy("zed"), Noisy("abc")
    try:
        fail()
    except ValueError:
        zed, abc = abc, zed
        print("swapped")
        zed = Noisy("new zed")
        zed, abc = abc, Noisy("new abc")
        print("unpacked")


def loop() -> None:
    item: object = Noisy("item")
    try:
        fail()
    except ValueError:
        for item in [Noisy("first"), Noisy("second")]:
            print("loop")
        item = None
        print("after")


# The inner clause unbinds the variables that the outer traceback shows.
def nested() -> None:
    abc = Noisy("abc")
    try:
        fail()
    except ValueError:
        try:
            abc = Noisy("second")
            fail()
        except ValueError:
            abc = Noisy("third")
            print("inner")
        abc = Noisy("fourth")
        print("outer")


# A name that the clause binds the exception to is rebound.
def named() -> None:
    abc: object = Noisy("abc")
    try:
        fail()
    except ValueError as abc:
        print("bound")
        abc = Noisy("instead")
        print("rebound")
    print("end")


def variables() -> str:
    traceback = sys.exc_info()[2]
    assert traceback is not None
    return str(sorted(traceback.tb_frame.f_locals.items()))


# The traceback shows each object as soon as it is stored.
def shown() -> None:
    text = "old"
    try:
        fail()
    except ValueError:
        print(variables())
        text = "new"
        print(variables())
        for text in ["first", "second"]:
            print(variables())


# Numbers change natively while the traceback holds their old values.
def numbers(count: int) -> float:
    total = 1.5
    items = [1, 2]
    try:
        fail()
    except ValueError:
        count += 2**70
        total *= 2
        items = [count, 3]
        items.append(4)
        items[0] = 5
        for item in items:
            total += item
    return total + count


# Nothing in the statement can raise.
def quiet() -> int:
    abc = 1
    try:
        abc = 2
    except:
        abc = 3
    finally:
        abc = 4
    return abc


def main() -> None:
    clause()
    for failing in [False, True]:
        try:
            cleanup(failing)
        except ValueError:
            print("caught")
    swapped()
    loop()
    nested()
    named()
    shown()
    print(numbers(7), quiet())


main()
