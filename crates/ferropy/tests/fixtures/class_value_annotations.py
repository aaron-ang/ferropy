from collections.abc import Callable


class A:
    pass


class B(A):
    pass


def name(x: type[A] | int) -> str:
    if isinstance(x, int):
        return "int"
    return x.__name__


def either(x: type[A] | A | None) -> str:
    if x is None:
        return "none"
    if isinstance(x, A):
        return "object"
    return x.__name__


def call(f: Callable[[], A] | int) -> str:
    if isinstance(f, int):
        return "int"
    return type(f()).__name__


table: list[Callable[..., str]] = [name, either]
print(table[0](A), table[0](3), table[1](B), table[1](B()), table[1](None))
calls: list[Callable[[Callable[[], A] | int], str]] = [call]
print(calls[0](A), calls[0](B), calls[0](7), calls[0](lambda: B()))


def count(f: Callable[[int], int] | str) -> int:
    if isinstance(f, str):
        return 0
    return f(-3)


counts: list[Callable[..., int]] = [count]
print(counts[0](abs), counts[0]("a"))
