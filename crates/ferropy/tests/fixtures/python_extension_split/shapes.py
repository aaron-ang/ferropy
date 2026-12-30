import sys


def boom(n: int) -> int:
    return 1 // n


class Split:
    @property
    def p(self) -> int:
        return 1

    def m(self) -> int:
        return 2

    @staticmethod
    def q() -> int:
        return 3
