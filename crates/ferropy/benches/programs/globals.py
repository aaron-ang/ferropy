# Read a module global in a hot loop. locals.py runs the same loop on a local.

STEP = 3


def accumulate(n: int) -> int:
    total = 0
    for i in range(n):
        total += STEP
    return total


print(accumulate(100000000))
