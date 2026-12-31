# Orders and hashes objects of dataclasses that hold every pair of edge values.
from __future__ import annotations

from dataclasses import dataclass

calls: list[str] = []


# Orders and hashes by parity, and logs each call.
class Parity:
    def __init__(self, n: int) -> None:
        self.n = n

    def __eq__(self, other: object) -> bool:
        calls.append(f"eq {self.n}")
        return isinstance(other, Parity) and self.n % 2 == other.n % 2

    def __lt__(self, other: object) -> bool:
        calls.append(f"lt {self.n}")
        return isinstance(other, Parity) and self.n % 2 < other.n % 2

    def __ge__(self, other: object) -> bool:
        calls.append(f"ge {self.n}")
        return isinstance(other, Parity) and self.n % 2 >= other.n % 2

    def __hash__(self) -> int:
        calls.append(f"hash {self.n}")
        return self.n % 2


@dataclass(frozen=True, order=True)
class Any:
    first: object
    second: object = None


@dataclass(order=True, unsafe_hash=True, slots=True)
class Same:
    first: object
    second: object = None


@dataclass(frozen=True, order=True, slots=True)
class Typed:
    f: float
    n: int = 0
    s: str = ""
    o: int | None = None
    u: int | str = 0
    t: tuple[float, ...] = ()


def compared(a: Any, b: Any) -> list[str]:
    found = []
    for op in range(6):
        try:
            if op == 0:
                result = a < b
            elif op == 1:
                result = a <= b
            elif op == 2:
                result = a > b
            elif op == 3:
                result = a >= b
            elif op == 4:
                result = a == b
            else:
                result = a != b
            found.append(str(result))
        except TypeError:
            found.append("TypeError")
    return found


def compared_typed(a: Typed, b: Typed) -> list[str]:
    found = [str(a == b), str(a != b)]
    try:
        found.append(f"{a < b} {a > b}")
        found.append(f"{a <= b} {a >= b}")
    except TypeError:
        found.append("TypeError")
    return found


def hashed(value: object) -> int | None:
    try:
        return hash(value)
    except TypeError:
        return None


def same_hash(a: object, b: object) -> str:
    left, right = hashed(a), hashed(b)
    if left is None or right is None:
        return f"{left is None} {right is None}"
    return str(left == right) if a == b else "different"


def drained() -> str:
    log = ", ".join(calls)
    calls.clear()
    return log


nan = float("nan")
values: list[object] = [
    None,
    False,
    0,
    1,
    True,
    -1,
    10**30,
    -0.0,
    1.0,
    nan,
    float("nan"),
    float("inf"),
    1j,
    "",
    "a",
    "\u00e9",
    b"",
    b"a",
    (),
    (1,),
    (1, "a"),
    (nan,),
    [],
    [1],
    [nan],
    {1},
    {1, 2},
    frozenset({1}),
    {"k": 1},
    Parity(1),
    Parity(3),
    Parity(2),
    Any(1),
    Any(2),
    Any([]),
    Same(1),
    Same(1, 2),
    Typed(1.0),
]

for a in values:
    for b in values:
        print(compared(Any(a), Any(b)), drained())
        print(compared(Any(1, a), Any(1, b)), drained())
        print(compared(Any(a, 1), Any(b, 2)), drained())
        print(same_hash(Any(a), Any(b)), same_hash(Same(1, a), Same(1, b)), drained())

floats = [0.0, -0.0, 1.0, nan, float("nan"), float("inf"), float("-inf"), 1e300]
unions: list[int | str] = [0, "", "0", 2**64]
objects = [Typed(f) for f in floats]
objects += [Typed(1.0, n) for n in (0, -1, 2**63, 10**30)]
objects += [Typed(1.0, 0, s) for s in ("a", "b", "\u00e9")]
objects += [Typed(1.0, 0, "", o) for o in (None, 0, 1)]
objects += [Typed(1.0, 0, "", None, u) for u in unions]
objects += [Typed(1.0, 0, "", None, 0, t) for t in ((), (1.0,), (nan,), (1.0, 2.0))]
for left in objects:
    print([compared_typed(left, right) for right in objects])
    print([same_hash(left, right) for right in objects])

ordered = [Typed(2.0, 1), Typed(1.0, 5), Typed(1.0, 2, "b"), Typed(1.0, 2, "a")]
print(sorted(ordered), min(ordered), max(ordered))
print(sorted(ordered, reverse=True), ordered < ordered[1:], (ordered[0], 1) > (ordered[1], 2))
print(len(set(ordered + ordered)), {item: item.n for item in ordered})
