import left
import right
from config import describe

TOTAL = left.value() + right.value()


def report(extra: int) -> int:
    return TOTAL + extra + right.OFFSET


if __name__ == "__main__":
    print(report(1))
    print(describe(TOTAL))
