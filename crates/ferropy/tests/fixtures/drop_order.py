# Native functions whose variables hold objects that say when they drop.
# Functions number their variables in the order in which the compiler first
# reaches the names, which decides the order in which they drop, so each
# name's place in the alphabet differs from its place in that order. The import
# makes the program fall back to CPython.
import gc

gc.disable()


class Noisy:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("drop", self.name)


def straight() -> None:
    zed = Noisy("zed")
    mid = Noisy("mid")
    abc = Noisy("abc")
    print("end")


# The arguments stay alive in the caller, so only the new values drop.
def parameters(zed: object, abc: object, *, kwd: object = None) -> int:
    mid = Noisy("mid")
    kwd = Noisy("kwd")
    abc = Noisy("abc")
    number = 1000
    zed = Noisy("zed")
    return number


def unpacked() -> None:
    zed, (mid, *abc), kit = Noisy("zed"), [Noisy("mid"), Noisy("abc")], Noisy("kit")
    print("end")


# An augmented target is compiled before the value.
def augmented() -> None:
    mid: list[object] = []
    zed: object = None
    abc: object = Noisy("abc")
    mid += [abc, zed]
    abc = Noisy("last abc")
    zed = Noisy("zed")


def annotated() -> None:
    abc: object
    zed: object = Noisy("zed")
    mid: object = Noisy("mid")
    abc = Noisy("abc")


# The name first appears in a branch that does not run.
def branches(flag: bool) -> None:
    if flag:
        zed = Noisy("no zed")
        mid = Noisy("no mid")
    else:
        abc = Noisy("abc")
        mid = Noisy("mid")
        zed = Noisy("zed")
    print("end")


def loops(n: int) -> None:
    for zed in [Noisy("zed 0"), Noisy("zed 1")]:
        mid = Noisy("mid")
    else:
        kit = Noisy("kit")
    while n:
        n -= 1
        abc = Noisy("abc")
    print("end")


# The handlers are compiled after the `else` clause.
def handlers(fail: bool) -> None:
    try:
        if fail:
            raise LookupError
        zed = Noisy("zed")
    except LookupError:
        abc = Noisy("abc")
        yes = Noisy("yes")
        mid = Noisy("mid")
    else:
        yes = Noisy("yes")
        abc = Noisy("abc")
    print("end")


# A `return` compiles the `finally` clause before the code after it.
def early(leave: bool) -> str:
    mid = Noisy("mid")
    try:
        if leave:
            return "early"
        abc = Noisy("abc")
        kit = Noisy("kit")
    finally:
        zed = Noisy("zed")
        kit = Noisy("last kit")
    return "late"


# A `break` compiles the clauses inside its loop alone.
def leaves(flag: bool) -> None:
    try:
        while True:
            try:
                if flag:
                    break
                zed = Noisy("zed")
                break
            finally:
                mid = Noisy("mid")
        kit = Noisy("kit")
    finally:
        abc = Noisy("abc")
    print("end")


def failing() -> None:
    zed = Noisy("zed")
    mid = Noisy("mid")
    abc = Noisy("abc")
    raise ValueError


straight()
print(parameters(1, 2))
unpacked()
augmented()
annotated()
branches(True)
branches(False)
loops(2)
handlers(False)
handlers(True)
print(early(True))
print(early(False))
leaves(True)
leaves(False)
try:
    failing()
except ValueError:
    print("caught")
