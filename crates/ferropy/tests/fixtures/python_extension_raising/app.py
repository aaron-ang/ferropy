try:
    import broken
except ZeroDivisionError:
    broken = None


def run() -> int:
    return 1
