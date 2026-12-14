# The loop in globals.py, reading a `Final` module global.

from typing import Final

STEP: Final = 3


def accumulate(n: int) -> int:
    total = 0
    for i in range(n):
        total += STEP
    return total


print(accumulate(100000000))
