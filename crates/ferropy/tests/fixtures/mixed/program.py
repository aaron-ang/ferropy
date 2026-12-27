# Functions that run natively in a mixed binary, called from a top level
# that runs from source. Each line of output compares with CPython. Nothing
# calls `untyped`, which only makes the program fall back. ty rejects the
# top level's `LABEL`, yet the functions that read its globals still run
# natively and read the values it binds at run time.
import logging
import sys
import types
from collections.abc import Callable
from typing import cast

import handlers
import helper

GREETING = "hello"
COUNT = 3
LABEL: int = "count"  # ty rejects the assignment


def constant_integer() -> int:
    return 1000


def constant_float() -> float:
    return 1.5


def constant_docstring() -> str:
    """non interned literal"""
    return "non interned literal"


def constant_bytes() -> bytes:
    return b"literal bytes"


def constant_folded() -> int:
    return 300 + 500


def constant_tuple() -> tuple[int, ...]:
    return (1000, 2000, 3000)


def constant_mutable() -> tuple[list[int], set[int], dict[str, int]]:
    return ([1000, 2000, 3000], {1000, 2000, 3000}, {"long key": 1, "other key": 2})


def format_constant(value: object) -> str:
    return f"{value:a b}"


class SpecRecorder:
    seen: str | None = None

    def __format__(self, spec: str) -> str:
        self.seen = spec
        return "formatted"


class Box:
    def __init__(self, value: int) -> None:
        self.value = value


# Subclasses whose operators return what no `int` or `float` does.
class MyInt(int):
    def __lt__(self, other):
        return "" if other == 0 else "custom"

    def __itruediv__(self, other):
        return "itruediv"

    __hash__ = int.__hash__


class MyFloat(float):
    def __eq__(self, other):
        return "feq"

    __hash__ = float.__hash__


# A builtins mapping that `LOAD_GLOBAL` reads through `__getitem__`.
class Missing(dict[str, object]):
    def __missing__(self, key: str) -> object:
        return lambda text: 99


def arithmetic(n: int) -> int:
    total = 0
    i = 0
    while i < n:
        if i % 3 == 0 and i != 6:
            total += i * 2
        elif not i > 7:
            total -= 1
        else:
            break
        i += 1
    else:
        total = -total
    return total


def big(n: int) -> int:
    value = 1
    for _ in range(n):
        value *= 1 << 40
    return value - (2**63) // 3


def floats(x: float, y: float) -> float:
    return x / y + x**0.5 - y % 2.5


def mixed_numbers(a: int, b: float) -> float:
    return a * b + a / 4


def divide(a: int, b: int) -> float:
    return a / b


def floor(a: int, b: int) -> int:
    return a // b - a % b


def compare(a: int, b: int, c: int) -> bool:
    return a < b <= c != a


def choose(items: list[int], fallback: list[int]) -> list[int]:
    return items or fallback


def unbound(flag: bool) -> int:
    if flag:
        result = 1
    return result


def label() -> str:
    return f"{LABEL}:{COUNT}"


def greet(name: str, punctuation: str = "!") -> str:
    return f"{GREETING}, {name}{punctuation} {name!r:>8} {COUNT:03d} {name!a}"


def collections(items: list[str], table: dict[str, int]) -> str:
    seen = set()
    for item in items:
        if item in seen:
            continue
        seen.add(item)
        table[item] = table.get(item, 0) + len(item)
    pair = (items[0], items[-1], items[1:3], items[::-2])
    return str(sorted(seen)) + str(pair) + str({"total": sum(table.values())})


def mutate(box: Box, values: list[int]) -> int:
    box.value += 10
    values[0] *= 7
    values[-1] -= box.value
    return box.value + values[0] + values[-1]


def fib(n: int) -> int:
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)


def loops(limit: int) -> list[int]:
    found = []
    for number in range(limit):
        if number % 2:
            continue
        if number > 12:
            break
        found.append(number)
    else:
        found.append(-1)
    return found


def scale(x: float, n: int) -> float:
    return x * n


def ratio(n: int, d: int) -> float:
    x = n
    x /= d
    return x


def huge() -> int:
    # More than 4300 decimal digits, which `int` converts only from a
    # power-of-two base.
    return 0x1000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000


def same(a: list[int], b: list[int], c: list[int] | None) -> list[bool]:
    return [a is b, a is not b, c is None, c is not None]


def choose_number(a: int, b: float, c: bool) -> float:
    return a if c else b


def bits(a: int, b: int) -> int:
    return (~a) ^ (a << b) | (a >> b) & 7 ^ +a


def shapes(x: int) -> str:
    items = {1, 2, x}
    data = b"a\x00b"
    return str(sorted(items)) + repr(data) + repr(...)


def keywords(items: list[int]) -> list[int]:
    return sorted(items, key=None, reverse=True)


def options(a: int, /, b: int, c: int = 3, *, d: int, e: str = "e") -> str:
    return f"{a} {b} {c} {d} {e}"


def fail(kind: int) -> int:
    if kind == 0:
        raise ValueError("value")
    if kind == 1:
        raise KeyError
    if kind == 2:
        raise RuntimeError("chained") from KeyError("cause")
    if kind == 3:
        raise TypeError("detached") from None
    if kind == 4:
        raise LookupError("class cause") from IndexError
    if kind == 5:
        raise
    return kind


def describe(error: BaseException) -> str:
    return (
        f"{type(error).__name__} {error} {error.__cause__!r} {error.__context__!r} "
        f"{error.__suppress_context__}"
    )


def spec(x: float, w: int) -> str:
    return f"{x:{w}.2f}|{x!s:>{w}}|{'s'!r:^{w + 2}}"


def big_decimal() -> int:
    return 123_456_789_012_345_678_901_234_567_890


def signed_zero(x: float) -> list[float]:
    return [x // -1.0, x % -1.0, x // 1.0, x % 1.0]


def order(a: list[int]) -> bool:
    if probe("left", 1) in probe_list("right", a):
        return True
    return False


def probe(tag: str, value: int) -> int:
    print(tag)
    return value


def probe_list(tag: str, values: list[int]) -> list[int]:
    print(tag)
    return values


def less(a: int, b: int) -> bool:
    return a < b


def equal(a: float, b: float) -> bool:
    return a == b


def chain(a: int, b: int, c: int) -> bool:
    return a < b < c


def surrogate() -> str:
    return "a\ud800b"


def surrogate_pair() -> str:
    return "\ud83d\ude00"


def reads() -> int:
    return len("ab")


def version() -> int:
    return 1


def version() -> int:
    return 2


# The runtime emitter has no Rust type for a `Logger`, but native code
# calls its methods as it calls any object's.
def level(name: str) -> int:
    log = logging.getLogger(name)
    return log.getEffectiveLevel()


# `Logger.warning` finds its caller by the running frames.
def warn(message: str) -> None:
    logging.getLogger("mixed").warning(message)


def untyped(x):
    return x


print(arithmetic(5), arithmetic(20), arithmetic(-1))
print(big(0), big(3))
print(floats(7.5, 2.0), floats(-1.0, 3.0))
print(mixed_numbers(3, 1.5), mixed_numbers(2**70, 0.5))
print(floor(17, 5), floor(-17, 5), floor(2**65, -7))
print(compare(1, 2, 3), compare(3, 2, 1), compare(1, 3, 3))
print(choose([], [1]), choose([2], [3]))
print(unbound(True))
print(greet("wörld"), greet("x", "?"), greet("y", punctuation="."))
print(collections(["b", "a", "b", "c"], {"a": 1}))
box = Box(1)
values = [2, 3, 4]
print(mutate(box, values), box.value, values)
print(fib(20), loops(10), loops(30), version())
print(scale(3, 2), scale(1.5, 3), ratio(7, 2))
print(huge().bit_length())
print(same(values, values, None), same([1], [1], [2]))
print(choose_number(1, 2.5, True), choose_number(1, 2.5, False))
print(bits(5, 2), bits(-5, 70), bits(1, 63))
print(shapes(3), keywords([3, 1, 2]), spec(3.14159, 8), big_decimal())
print(signed_zero(0.0), signed_zero(-0.0), signed_zero(float("nan")), signed_zero(5.5))
print(order([1]))
print(options(1, 2, d=4), options(1, b=2, c=5, d=6, e="x"), options(1, 2, 3, e="y", d=4))
print(repr(less(MyInt(1), 2)), repr(equal(MyFloat(1.0), 1.0)), repr(chain(MyInt(1), 0, 5)))
print(repr(ratio(MyInt(6), 2)), ascii(surrogate()), ascii(surrogate_pair()))
# Edited source at the same place as a native body runs as edited.
edited: dict[str, object] = {}
code = fib.__code__
text = "\n" * (code.co_firstlineno - 1) + "def fib(n: int) -> int:\n    return -n\n"
exec(compile(text, code.co_filename, "exec"), edited)
print(cast(Callable[[int], int], edited["fib"])(5))
# Functions that Python creates from a native body's code, with their own
# builtins.
print(types.FunctionType(reads.__code__, {"__builtins__": {"len": lambda text: 7}})())
print(types.FunctionType(reads.__code__, {"__builtins__": Missing()})())
print(helper.scale(4), helper.scale(2**62), helper.tag("x"))
for constant in [
    constant_integer, constant_float, constant_docstring, constant_bytes,
    constant_folded, constant_tuple,
]:
    print(constant() is constant())
first = constant_mutable()
second = constant_mutable()
print(first is not second, *(first[i] is not second[i] for i in range(3)))
print(first[0][0] is second[0][0], first[0][0] is constant_integer())
print(next(iter(first[1])) is next(iter(second[1])))
source_key = next(
    key
    for item in constant_mutable.__code__.co_consts
    for key in (item if type(item) is tuple else (item,))
    if type(key) is str and key == "long key"
)
print(next(iter(first[2])) is source_key)
recorder = SpecRecorder()
print(format_constant(recorder))
source_spec = next(
    item for item in format_constant.__code__.co_consts
    if type(item) is str and item == "a b"
)
print(recorder.seen is source_spec)

logging.basicConfig(stream=sys.stdout, format="%(levelname)s %(funcName)s: %(message)s")
warn("careful")
print(level("mixed"))
COUNT = 42
GREETING = "bye"
print(greet("again"), label())
any_greet = cast(Callable[..., object], greet)
any_options = cast(Callable[..., object], options)
calls: list[Callable[[], object]] = [
    lambda: divide(1, 0),
    lambda: floats(1.0, 0.0),
    lambda: floor(1, 0),
    lambda: unbound(False),
    lambda: any_greet(),
    lambda: any_greet("a", "b", "c"),
    lambda: any_greet(nam="a"),
    lambda: any_options(1, 2),
    lambda: any_options(a=1, b=2, d=3),
    lambda: any_options(1, 2, d=3, f=4),
    lambda: any_options(1, 2, 3, 4, d=5),
    lambda: any_options(1, 2, b=3, d=4),
    lambda: any_options(1),
    lambda: compare(1, cast(int, "2"), 3),
    lambda: mutate(Box(1), []),
    lambda: ratio(1, 0),
    lambda: bits(1, -1),
    types.FunctionType(reads.__code__, {"__builtins__": 42}),
]
for call in calls:
    try:
        call()
    except Exception as error:
        print(type(error).__name__, error)
# Native calls read the keyword defaults the function holds when they run.
kwdefaults = cast(dict[str, object], options.__kwdefaults__)
kwdefaults["d"] = 40
kwdefaults["e"] = "f"
print(options(1, 2), any_options(1, 2, e=50))
del kwdefaults["d"]
# Replacing the defaults sends later calls to the source.
options.__defaults__ = (30,)
options.__kwdefaults__ = {"d": 40, "e": "f"}
print(options(1, 2), any_options(1, 2, e=50))
options.__kwdefaults__ = None
for call in [lambda: any_options(1, 2), lambda: any_options(1, 2, d=4)]:
    try:
        print(call())
    except TypeError as error:
        print(error)
# Exceptions that native code raises, inside and outside a handler.
for kind in range(7):
    try:
        print(fail(kind))
    except Exception as error:
        print(describe(error))
try:
    raise OSError("outer")
except OSError:
    for kind in range(6):
        try:
            fail(kind)
        except Exception as error:
            print(describe(error))
    # `try` statements in native code, under a handler of the caller.
    print(handlers.catch(0), handlers.chains(1))
    try:
        handlers.propagates(1)
    except RuntimeError as error:
        print(describe(error))
    print(repr(sys.exception()))
# `try` statements in native code.
tries: list[Callable[[], object]] = [
    *[lambda kind=kind: handlers.catch(kind) for kind in range(5)],
    handlers.releases,
    lambda: handlers.flows(5),
    lambda: handlers.flows(2),
    *[lambda kind=kind: handlers.overrides(kind) for kind in range(4)],
    *[lambda kind=kind: handlers.chains(kind) for kind in range(5)],
    *[lambda kind=kind: handlers.propagates(kind) for kind in range(3)],
    handlers.invalid,
    lambda: handlers.nests(5),
    lambda: handlers.nests(0),
    handlers.more,
]
for attempt in tries:
    try:
        print(attempt())
    except Exception as error:
        print(describe(error))
print(repr(sys.exception()))
del COUNT
try:
    greet("gone")
except NameError as error:
    print(error)
print(divide(1, 0))
