from ferropy import *

__all__ = ["double"]


@native
def double(x: int) -> int:
    return x * 2
