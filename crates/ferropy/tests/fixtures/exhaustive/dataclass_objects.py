# Compares and prints objects of dataclasses that hold every pair of edge values.
from __future__ import annotations

from dataclasses import KW_ONLY, dataclass, field

calls: list[str] = []


# Equal to any object of its class with the same parity, and logs each call.
class Parity:
    def __init__(self, n: int) -> None:
        self.n = n

    def __eq__(self, other: object) -> bool:
        calls.append(f"eq {self.n}")
        return isinstance(other, Parity) and self.n % 2 == other.n % 2

    def __repr__(self) -> str:
        calls.append(f"repr {self.n}")
        return f"Parity({self.n})"


class Unequal:
    def __eq__(self, other: object) -> bool:
        return False

    def __repr__(self) -> str:
        return "Unequal()"


@dataclass
class Any:
    first: object
    second: object = None


@dataclass
class Same:
    first: object
    second: object = None


@dataclass
class Typed:
    f: float
    n: int = 0
    s: str = ""
    o: int | None = None
    u: int | str = 0


@dataclass
class Node:
    value: int
    next: Node | None = None
    children: list[Node] = field(default_factory=list)


def factory() -> list[int]:
    calls.append("factory")
    return [1]


@dataclass
class Mixed:
    a: int
    b: int = 2
    c: list[int] = field(default_factory=factory)
    _: KW_ONLY
    d: str
    e: list[int] = field(default_factory=list)

    def __post_init__(self) -> None:
        calls.append(f"post {self.a}")


def equal(a: object, b: object) -> bool:
    return a == b


def unequal(a: object, b: object) -> bool:
    return a != b


def text(value: object) -> str:
    return repr(value)


def equal_typed(a: Typed, b: Typed) -> bool:
    return a == b


def equal_nodes(a: Node, b: Node) -> bool:
    return a == b


def one(value: object) -> Any:
    return Any(value)


def two(first: object, second: object) -> Any:
    return Any(first, second=second)


def other(first: object, second: object) -> Same:
    return Same(first, second)


def typed(f: float, n: int, s: str, o: int | None, u: int | str) -> Typed:
    return Typed(f, n, s, o, u)


def required(a: int, d: str) -> Mixed:
    return Mixed(a, d=d)


def given(a: int, b: int, c: list[int], d: str) -> Mixed:
    return Mixed(e=c, d=d, c=c, b=b, a=a)


def link(node: Node, to: Node) -> None:
    node.next = to
    node.children.append(to)


def link_value(holder: Any, value: object) -> None:
    holder.second = value


def drained() -> str:
    log = ", ".join(calls)
    calls.clear()
    return log


nan = float("nan")
nested = one(1)
values: list[object] = [
    None,
    0,
    False,
    1,
    True,
    10**30,
    0.0,
    -0.0,
    1.0,
    nan,
    float("nan"),
    float("inf"),
    "",
    "a'b",
    "\n",
    b"a",
    (),
    (nan,),
    [],
    [nan],
    {"k": nan},
    Parity(1),
    Parity(3),
    Parity(2),
    Unequal(),
    nested,
    one(1),
    one(True),
    one(nan),
    one(nested),
    other(1, None),
    typed(1.0, 1, "", None, 1),
]

for a in values:
    print(text(one(a)), text(two(a, a)), drained())
    for b in values:
        x, y = one(a), one(b)
        print(equal(x, y), unequal(x, y), equal(x, b), equal(a, y), drained())
        x, y = two(1, a), two(1, b)
        print(equal(x, y), equal(x, x), equal(two(a, 1), two(b, 2)), drained())
        print(equal(x, other(1, b)), equal(two(a, b), two(a, b)), drained())

floats = [0.0, -0.0, 1.0, nan, float("nan"), float("inf"), float("-inf"), 1e300]
numbers = [0, -1, 2**63, 10**30]
unions: list[int | str] = [0, "", "0", 2**64]
options = [None, 0, 1]
objects = [typed(f, 0, "", None, 0) for f in floats]
objects += [typed(1.0, n, "", None, 0) for n in numbers]
objects += [typed(1.0, 0, s, None, 0) for s in ("a", "\"'", "\u00e9")]
objects += [typed(1.0, 0, "", o, 0) for o in options]
objects += [typed(1.0, 0, "", None, u) for u in unions]
for left in objects:
    print(text(left))
    print([equal_typed(left, right) for right in objects])

# Objects that hold themselves, directly or through each other.
first, second, third = Node(1), Node(2), Node(1)
link(first, first)
link(second, third)
link(third, second)
for node in (first, second, third):
    print(text(node))
print(equal_nodes(first, second), equal_nodes(second, third))
loop, holder = one(1), one(2)
link_value(loop, [loop, {"k": holder}])
link_value(holder, (loop, holder))
print(text(loop), text(holder), text([loop, holder]))

for n in (0, 1, 2**64):
    print(text(required(n, "d")), drained())
    print(text(given(n, 3, [n], "x")), drained())
    print(equal(required(n, "d"), required(n, "d")), drained())
