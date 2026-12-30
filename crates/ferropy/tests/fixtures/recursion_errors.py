import doctest


def descend(n: int) -> int:
    return descend(n - 1) if n else 0


def power(base: int, exponent: int) -> float:
    """
    >>> power(3, 4)
    81
    >>> power(2, -1)
    Traceback (most recent call last):
        ...
    RecursionError: maximum recursion depth exceeded
    """
    return base * power(base, exponent - 1) if exponent else 1


def user_error() -> None:
    raise RecursionError("user message")


def caught() -> None:
    try:
        print(descend(-1))
    except RecursionError:
        print("RecursionError")
    try:
        print(descend(-1))
    except RuntimeError:
        print("RuntimeError")
    try:
        print(descend(-1))
    except Exception:
        print("Exception")


caught()

for function in (lambda: descend(-1), user_error):
    try:
        function()
    except RecursionError as error:
        print(type(error).__name__, str(error))

print("doctest", doctest.testmod().failed)
