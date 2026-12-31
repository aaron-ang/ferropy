from typing import TypeVar


class A:
    def name(self) -> str:
        return "A"


class B(A):
    pass


class Other:
    pass


class Failure(ValueError):
    pass


class Mixed(A, Other):
    pass


T = TypeVar("T")
U = TypeVar("U", bound=A)


def early(x: T) -> str:
    if isinstance(x, B):
        return "B"
    if isinstance(x, Other):
        return "Other"
    if isinstance(x, A):
        return x.name()
    return "other"


def nested(x: T) -> str:
    if not isinstance(x, B):
        if isinstance(x, A):
            return x.name()
        return "other"
    return "B"


def ternary(x: T) -> str:
    return "B" if isinstance(x, B) else "A" if isinstance(x, A) else "other"


def operands(x: T) -> bool:
    return not isinstance(x, B) and isinstance(x, A)


def after_match(x: T) -> str:
    match x:
        case B():
            return "B"
        case _:
            return "A" if isinstance(x, A) else "other"


def bounded(x: U) -> str:
    if isinstance(x, B):
        return "B"
    return "A" if isinstance(x, A) else "other"


def tuples(x: T) -> str:
    if isinstance(x, (B, int)):
        return "B"
    return "A" if isinstance(x, (str, A)) else "other"


def union(x: T | None) -> str:
    if isinstance(x, B):
        return "B"
    return "A" if isinstance(x, A) else "other"


def builtin_exception(x: T) -> str:
    if isinstance(x, KeyError):
        return "KeyError"
    return "LookupError" if isinstance(x, LookupError) else "other"


def program_exception(x: T) -> str:
    if isinstance(x, Failure):
        return "Failure"
    return "ValueError" if isinstance(x, ValueError) else "other"


class Holder:
    def kind(self) -> str:
        if isinstance(self, Both):
            return "Both"
        return "Other" if isinstance(self, Other) else "Holder"


class Both(Holder, Other):
    pass


class Another(Holder, Other):
    pass


print(early(B()), early(A()), early(Other()), early(1), early(Mixed()))
print(nested(B()), nested(A()), nested(1))
print(ternary(B()), ternary(A()), ternary(1))
print(operands(B()), operands(A()), operands(1))
print(after_match(B()), after_match(A()), after_match(1))
print(bounded(B()), bounded(A()))
print(tuples(B()), tuples(A()), tuples("a"), tuples(1), tuples(None))
print(union(B()), union(A()), union(1), union(None))
print(builtin_exception(KeyError()), builtin_exception(IndexError()), builtin_exception(1))
print(program_exception(Failure()), program_exception(ValueError()), program_exception(1))
print(Holder().kind(), Both().kind(), Another().kind())
