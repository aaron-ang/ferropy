from collections.abc import Callable
from typing import Final

from state import attempts, select_value

SCALE: Final = 3
counts: dict[str, int] = {}
print("loading", __name__)
attempts.append(0)
print(SCALE // (len(attempts) - 1))


def tally(word: str) -> int:
    """Count calls for a word.

    ```
    print(tally("Ada"))
    ```

        assert isinstance(tally("Ada"), int)

    > ```
    > print(tally("Ada"))
    > ```

    ```rust
    assert_eq!(1 + 1, 2);
    ```
    """
    counts[word] = counts.get(word, 0) + 1
    return counts[word] * SCALE


def type(x: int, step: int = 1) -> int:
    return x + step


def gen(_: int, __: int) -> int:
    return _ - __


def describe(x: int) -> str:
    return f"{x!r} {x + 1}"


def _hidden() -> int:
    return 0


if __name__ == "__main__":
    print("main block")


def describe_pair(x: int, y: int | None) -> str:
    return f"{x!r} {y!r}"


def _identity(n: int) -> int:
    return select_value(1, n)


def descend(n: int) -> int:
    if n <= 1:
        return _identity(n)
    return descend(n - 1)


def optional(n: int | None) -> int | None:
    return n


def scaled(x: int) -> str:
    def times(k: int) -> int:
        return x * k

    return f"{times(SCALE)!r}"


def apply(f: Callable[[int], int], x: int) -> int:
    return f(x) + f(SCALE)


def relay(g: Callable[[int], int], n: int) -> int:
    if n == 0:
        return g(n)
    return relay(lambda v: g(v) + 1, n - 1)


def _twice(x: int) -> int:
    return 2 * x


def doubled(x: int) -> int:
    return apply(_twice, x) + len(sorted([x, 1], key=_twice))
