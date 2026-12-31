from typing import TypeVar


class A:
    pass


class B(A):
    pass


class C:
    pass


class Failure(ValueError):
    pass


T = TypeVar("T")


def classes(x: T) -> str:
    if isinstance(x, B):
        return "B"
    if isinstance(x, C):
        return "C"
    if isinstance(x, (int, str)):
        return "value"
    if isinstance(x, KeyError):
        return "KeyError"
    if isinstance(x, IndexError):
        return "IndexError"
    if isinstance(x, Failure):
        return "Failure"
    return "other"


def general_first(x: T) -> str:
    if isinstance(x, (A, LookupError)):
        if isinstance(x, B):
            return "B"
        return "general"
    if isinstance(x, C):
        return "C"
    return "other"


def matched(x: T) -> str:
    match x:
        case B():
            return "B"
        case A():
            return "A"
        case _:
            return "other"


def held(x: T, kind: type[A]) -> bool:
    if isinstance(x, B):
        return False
    return isinstance(x, kind)


Kinds = (A, int)


def nested(x: T) -> bool:
    if isinstance(x, B):
        return False
    return isinstance(x, ((A,), str))


def named(x: T) -> bool:
    if isinstance(x, B):
        return False
    return isinstance(x, Kinds)


def anything(x: object) -> str:
    if isinstance(x, B):
        return "B"
    return "A" if isinstance(x, A) else "other"


for name in (classes(B()), classes(A()), classes(C()), classes(1), classes("a"), classes(None)):
    print(name)
print(classes(KeyError()), classes(IndexError()), classes(Failure()), classes(ValueError()))
print(general_first(B()), general_first(A()), general_first(KeyError()), general_first(C()))
print(matched(B()), matched(A()), matched(1))
print(held(B(), A), held(A(), A), held(1, A))
print(nested(B()), nested(A()), nested(1), named(B()), named(A()), named(1), named(None))
print(anything(B()), anything(A()), anything(1))
