from typing import overload


@overload
def echo(x: int) -> int: ...
@overload
def echo(x: str) -> str: ...
def echo(x: int | str) -> int | str:
    """Return the argument."""
    return x


def total(n: int) -> int:
    return echo(n) + len(echo("text"))
