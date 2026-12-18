FACTOR = 5


def scale(n: int) -> int:
    return n * FACTOR + 1


def tag(name: str) -> str:
    return "<" + name.upper() + ">"
