import typing
from collections.abc import Callable, Iterable
from typing import AnyStr, TypeVar

T = TypeVar("T")
K = TypeVar("K")
Number = TypeVar("Number", int, float)
Flag = TypeVar("Flag", int, bool)
Real = TypeVar("Real", bound=float)
Text = typing.TypeVar("Text", bound=str)
Count = TypeVar("Count", bound=int)
Maybe = TypeVar("Maybe", bound="str | None")
Numbers = TypeVar("Numbers", bound=list[int])


def identity(x: T) -> T:
    return x


def double(n: Number) -> Number:
    return n + n


def flag(x: Flag) -> Flag:
    return x


def larger(a: Real, b: Real) -> Real:
    return a if a > b else b


def shout(text: Text) -> list[Text]:
    print(text + "!", len(text), text[0], text < "m", text in "hey you", f"{text:>5}")
    return [text for _ in range(2)]


def count(n: Count) -> Count:
    print(n + 1, n // 2, -n)
    return n


def maybe(text: Maybe) -> Maybe:
    print("none" if text is None else f"{text}?")
    return text


def grow(xs: Numbers) -> int:
    total = 0
    for x in xs:
        total += x
    xs.append(total)
    return xs[-1] + len(xs)


def any_text(text: AnyStr) -> AnyStr:
    return text


def find(items: list[T], test: Callable[[T], bool]) -> T | None:
    for item in items:
        if test(item):
            return item
    return None


def apply(f: Callable[[T], K], x: T) -> K:
    return f(x)


def compose(f: Callable[[T], K], g: Callable[[K], Text], x: T) -> Text:
    return g(f(x))


def fold(items: Iterable[T], start: K, f: Callable[[K, T], K]) -> K:
    total = start
    for item in items:
        total = f(total, item)
    return total


def group(items: Iterable[T], key: Callable[[T], K]) -> dict[K, list[T]]:
    groups: dict[K, list[T]] = {}
    for item in items:
        k = key(item)
        if k in groups:
            groups[k].append(item)
        else:
            groups[k] = [item]
    return groups


def unique(items: Iterable[T]) -> list[T]:
    found: list[T] = []
    for item in items:
        if item not in found:
            found.append(item)
    return found


def best(items: list[T], score: Callable[[T], float]) -> T:
    return max(items, key=score)


def pair(a: T, b: K) -> tuple[K, T]:
    return b, a


def either(first: bool, a: T, b: K) -> T | K:
    return a if first else b


def get(d: dict[K, T], key: K, default: T) -> T:
    return d.get(key, default)


def fallback(x: T | None, default: T) -> T:
    return default if x is None else x


def repeat(x: T, times: int = 2, last: T | None = None) -> list[T]:
    if times == 0:
        return [] if last is None else [last]
    rest = repeat(x, times - 1, last)
    rest.append(x)
    return rest


def outer(x: T) -> list[T]:
    items: list[T] = []

    def add(y: T) -> None:
        items.append(x)
        items.append(y)

    add(x)
    return items


def swapped(a: T, b: T) -> tuple[T, T]:
    a, b = b, a
    return a, b


def describe(x: T) -> str:
    if isinstance(x, int):
        return f"int {x + 1}"
    if x is None:
        return "none"
    return f"{x!r} {x} {str(x)} {x == 1} {not x}"


def kind(x: T) -> str:
    if isinstance(x, bool):
        return "bool"
    if isinstance(x, str):
        return x + "s"
    return "other"


def keyed(x: T) -> dict[T, int]:
    return {x: 1}


def fail(x: T) -> T:
    raise ValueError(f"{x}")


def length(text: str) -> int:
    return len(text)


def add_length(total: int, text: str) -> int:
    return total + len(text)


def negated(n: int) -> float:
    return -n


def big(n: int) -> int:
    return n


print(identity(1) + 1, identity("a") + "b", identity(True), identity(None), identity(1.5) * 2)
print(identity(1j), identity([1, 2])[0], identity({"a": 1})["a"], identity((1, "b"))[1] + "c")
print(identity(identity(3)) + 1, identity([1, 2])[1:], len(identity("abc")))
print(double(2), double(1.5), flag(True), flag(2), big(flag(2)))
print(larger(1, 2), larger(1.5, 1), larger(True, False), any_text("t"))
print(shout("hey")[1] + ".", count(5) + 1, count(True), maybe(None), maybe("x"))
print(big(count(1180591620717411303424)) + 1, grow([1, 2]))
print(find([1, 2, 3], lambda n: n > 1), find(["a"], lambda s: s == "b"))
print(apply(length, "abc") + 1, apply(len, "abcd"), apply(str, 5) + "!", apply(lambda n: n * 2, 4))
print(compose(len, str, "abc") + "!", fold(["a", "bc"], 0, add_length) + 1)
print(group(["a", "bb", "cc"], length), group([1, 2, 3], lambda n: n % 2 == 0))
print(unique([1, 2, 1]), unique(n % 2 for n in [1, 2, 3]), unique("abca"))
print(best([2, 9, 4], negated) + 1, pair(1, "x"), pair(1, "x")[0] + "y")
print(either(True, 1, "a"), either(False, 1, "a"), get({"a": 1}, "b", 5) + 1)
print(fallback(None, 4) + 1, fallback("a", "b") + "c")
print(repeat("a"), repeat(1, 1, last=2), outer(4), swapped(1, 2)[0] + 1)
print(describe(4), describe(None), describe("q"), describe([1]), describe(True), describe(0.0))

value = either(len("ab") > 1, 1, "s")
if isinstance(value, int):
    print(value + 1)
else:
    print(value + "x")
shared = [1]
identity(shared).append(2)
identity(3)
for number, text in identity([(1, "a")]):
    print(number + 1, text + "b", shared)
print(keyed("a"), kind(True), kind("a"), kind(1))
try:
    print(keyed([1]))
except TypeError:
    print("unhashable")
try:
    print(fail(3) + 1)
except ValueError as error:
    print(error)
