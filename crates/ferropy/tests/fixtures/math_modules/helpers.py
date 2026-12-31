from math import sqrt as root


def norm(x: float) -> float:
    return root(x * x)


def gcd_of(first: int, second: int) -> int:
    import math

    return math.gcd(first, second)
