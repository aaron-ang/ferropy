from collections.abc import Coroutine
from typing import Any


async def base() -> int:
    return 0


async def wrap(c: Coroutine[Any, Any, int]) -> int:
    return await c + 1


def build(n: int) -> Coroutine[Any, Any, int]:
    c = base()
    for _ in range(n):
        c = wrap(c)
    return c


c = build(100000)
print("built")
c.close()
print("closed")
del c
print("dropped")
