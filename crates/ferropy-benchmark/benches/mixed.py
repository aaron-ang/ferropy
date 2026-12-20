def add(a: int, b: int) -> int:
    return a + b


def total(xs: list[int]) -> int:
    s = 0
    for x in xs:
        s += x
    return s


def untyped(x):
    return x
