__all__ = [
    "caught",
    "constant_bytes",
    "constant_float",
    "constant_integer",
    "constant_string",
    "containers",
    "divide",
    "factorial",
    "fail",
    "folded",
    "preserve",
    "square",
]


def square(x: int) -> int:
    return x * x


def preserve(x: str) -> str:
    return x


def divide(a: int, b: int = 2, /, *, offset: int = 0) -> float:
    return a / b + offset


def constant_integer() -> int:
    return 1000


def constant_float() -> float:
    return 1.5


def constant_string() -> str:
    "same value"
    return "same value"


def constant_bytes() -> bytes:
    return b"same bytes"


def folded() -> int:
    return 300 + 500


def containers() -> tuple[list[int], set[int], dict[str, int]]:
    return [1000, 2000, 3000], {1000, 2000, 3000}, {"one": 1000, "two": 2000}


def factorial(n: int) -> int:
    return _factorial(n)


def _factorial(n: int) -> int:
    if n < 2:
        return 1
    return n * _factorial(n - 1)


def hidden(n: int) -> int:
    return n + 1


def fail(n: int) -> int:
    return 10 // n


def caught() -> str:
    try:
        fail(0)
    except ZeroDivisionError as error:
        trace = error.__traceback__
        if trace is None:
            return "missing"
        return trace.tb_frame.f_code.co_name
    return "missing"
