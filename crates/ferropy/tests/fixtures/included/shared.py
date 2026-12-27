import sys

print("shared")


def double(n: int) -> int:
    return n * 2


def frame() -> str:
    return sys._getframe(1).f_code.co_name


def caller() -> str:
    return frame()
