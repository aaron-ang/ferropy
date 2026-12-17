from config import SCALE, describe

OFFSET = describe(2)


def value() -> int:
    return OFFSET + SCALE
