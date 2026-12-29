from collections.abc import Callable


class A:
    pass


class B(A):
    pass


class C:
    pass


class MyErr(ValueError):
    pass


type Mixed = int | str
VALUES: list[object] = [True, 3, 1.5, 2j, "s", None, [1], A(), B(), C(), KeyError(1), ValueError(2), MyErr(3), b"b"]


def check(name: str, take: Callable[..., None]) -> None:
    out: list[str] = []
    for value in VALUES:
        try:
            take(value)
            out.append("y")
        except TypeError:
            out.append("-")
    line = ""
    for mark in out:
        line += mark
    print(name, line)


def as_bool(v: object) -> None:
    x: bool = StopIteration(v).value


def as_int(v: object) -> None:
    x: int = StopIteration(v).value


def as_float(v: object) -> None:
    x: float = StopIteration(v).value


def as_complex(v: object) -> None:
    x: complex = StopIteration(v).value


def as_int_none(v: object) -> None:
    x: int | None = StopIteration(v).value


def as_float_none(v: object) -> None:
    x: float | None = StopIteration(v).value


def as_mixed(v: object) -> None:
    x: Mixed = StopIteration(v).value


def as_float_list(v: object) -> None:
    x: float | list[int] | None = StopIteration(v).value


def as_classes(v: object) -> None:
    x: B | C = StopIteration(v).value


def as_key(v: object) -> None:
    x: KeyError = StopIteration(v).value


def as_either(v: object) -> None:
    x: KeyError | MyErr | A = StopIteration(v).value


def as_interrupt(v: object) -> None:
    x: KeyboardInterrupt | int = StopIteration(v).value


def as_object(v: object) -> None:
    x: object = StopIteration(v).value


def p_int(v: int) -> None:
    pass


def p_float(v: float) -> None:
    pass


def p_complex(v: complex) -> None:
    pass


def p_mixed(v: Mixed) -> None:
    pass


def p_key(v: KeyError | None = None) -> None:
    pass


def p_classes(v: B | C) -> None:
    pass


check("bool", as_bool)
check("int", as_int)
check("float", as_float)
check("complex", as_complex)
check("int|None", as_int_none)
check("float|None", as_float_none)
check("int|str", as_mixed)
check("float|list|None", as_float_list)
check("B|C", as_classes)
check("KeyError", as_key)
check("KeyError|MyErr|A", as_either)
check("KeyboardInterrupt|int", as_interrupt)
check("object", as_object)
check("p int", p_int)
check("p float", p_float)
check("p complex", p_complex)
check("p int|str", p_mixed)
check("p KeyError|None", p_key)
check("p B|C", p_classes)
