# The loop in globals.py, reading a local instead of a module global.


def accumulate(n: int) -> int:
    step = 3
    total = 0
    for i in range(n):
        total += step
    return total


print(accumulate(100000000))
