# Native functions that assign to several targets, called from a top level
# that runs from source. The output shows the order in which values are
# evaluated, stored and dropped, the identity of the stored objects, and the
# errors, whose tracebacks compare with CPython's. Releases drop the locals of
# a function that ends in different orders, so functions first unbind objects
# that say when they are dropped.
import traceback
from collections.abc import Callable, Iterable, Iterator


# An object that says when it is dropped.
class Noisy:
    def __init__(self, name: str) -> None:
        self.name = name

    def __repr__(self) -> str:
        return f"Noisy({self.name!r})"

    def __del__(self) -> None:
        print("drop", self.name)


# An iterator that says each step and drops with a message, and that fails
# at one step.
class Steps:
    def __init__(self, count: int, fail: int = -1, hint: int = 0) -> None:
        self.count = count
        self.fail = fail
        self.hint = hint
        self.step = 0

    def __iter__(self) -> "Steps":
        print("iter")
        return self

    def __next__(self) -> Noisy:
        step = self.step
        print("next", step)
        if step == self.fail:
            raise LookupError(step)
        if step == self.count:
            raise StopIteration
        self.step += 1
        return Noisy(f"item {step}")

    def __length_hint__(self) -> int:
        print("hint")
        return self.hint

    def __del__(self) -> None:
        print("drop steps")


# Attributes and items that say when they are stored and refuse some.
class Slots:
    def __init__(self, name: str) -> None:
        object.__setattr__(self, "name", name)

    def __setattr__(self, name: str, value: object) -> None:
        print("set", self.name, name, value)
        if name == "refused":
            raise AttributeError(name)
        object.__setattr__(self, name, value)

    def __setitem__(self, key: str, value: object) -> None:
        print("store", self.name, key, value)
        if key == "refused":
            raise KeyError(key)

    name: str
    first: object
    refused: object


# An `int` that keeps what it is added to.
class Keeper(int):
    kept: object = None

    def __add__(self, other: int) -> int:
        Keeper.kept = other
        return int(self) + int(other)


class Items:
    def __getitem__(self, index: int) -> int:
        if index == 2:
            raise IndexError
        return index * 1000


class Closed:
    __iter__ = None


class Doubled(tuple[int, ...]):
    def __iter__(self) -> Iterator[int]:
        return iter([2000, 4000])


class Point:
    def __init__(self, x: int, y: int) -> None:
        self.x, self.y = x, y

    def swap(self) -> None:
        self.x, self.y = self.y, self.x


def say(name: str) -> str:
    print("evaluate", name)
    return name


def at(slots: list[Slots], index: int) -> Slots:
    print("target", index)
    return slots[index]


def fibonacci(n: int) -> int:
    a, b = 0, 1
    for _ in range(n):
        a, b = b, a + b
    return a


def gcd(a: int, b: int) -> int:
    while b:
        a, b = b, a % b
    return a


def rotate(n: int) -> list[int]:
    a, b, c = n + 1000, n + 2000, n + 3000
    before = [a, b, c]
    a, b, c = b, c, a
    return before + [a, b, c]


def swap_numbers(x: int, y: float) -> list[object]:
    a = x * 1000
    b = a + 1
    seen: list[object] = [a]
    a, b = b, a
    seen += [a, b, a]
    f, g = y * 2.5, y * 3.5
    f, g = g, f
    seen += [f, g, f]
    p, q = a, a
    a, c = c, b = a, b
    seen += [p, q, a, b, c]
    return seen


def repeats(x: int) -> list[object]:
    a = x * 1000
    b = x * 2000
    seen: list[object] = [a, b]
    a, b, c = b, b, a
    seen += [a, b, c]
    a = x * 1000
    b = x * 2000
    a, b = b, b
    seen += [a, b]
    a = x * 3000
    b, c = a, a
    seen += [a, b, c]
    a, a = x * 4000, x * 5000
    seen.append(a)
    d = x * 6000
    a, b = (d if x else 0), d
    seen += [a, b, d]
    d, b = d, (d if x else 0)
    seen += [b, d]
    return seen


# `a + b` gives Python code the object that `a` then holds.
def keeps(a: int, n: int) -> list[object]:
    b = n * 1000
    a, b = b, a + b
    return [a, Keeper.kept, b]


def widens(x: int) -> list[object]:
    a, b = x, 1.5
    c, d = True, x
    a, b = b, a
    c, d = d, c
    return [a, b, c, d]


def constants() -> list[object]:
    a, b = 1000, 2000
    c, d, e = 1000, -2000, "text"
    f, g, h, i = 1000, 2000, 3.5, None
    j, k = [1000, 2000]
    l, m, n = [1000, 2000, 3.5]
    o, = 1000,
    p, q = (1000, 2000)[0], 3000
    r = 3000
    return [a, c, f, j, l, o, p, b, g, k, m, q, r, h, n, d, e, i]


def sort(values: list[int]) -> list[int]:
    count = len(values)
    for i in range(count):
        for j in range(count - 1 - i):
            if values[j] > values[j + 1]:
                values[j], values[j + 1] = values[j + 1], values[j]
    return values


def native_sort(n: int) -> list[object]:
    xs = [n * 1000, n * 500, n * 700, n * 100]
    first, second = xs[0], xs[1]
    seen: list[object] = [first, second]
    xs[0], xs[1] = xs[1], xs[0]
    for i in range(len(xs)):
        for j in range(len(xs) - 1 - i):
            if xs[j] > xs[j + 1]:
                xs[j], xs[j + 1] = xs[j + 1], xs[j]
    last = n
    for x in xs:
        last, x = x, last
        seen += [last, x]
    ys, zs = xs, xs
    ys.append(n)
    seen += zs
    return seen


def index_after_store(items: list[int], i: int) -> list[int]:
    i, items[i] = 2, i * 1000
    items[i], i = 9, 0
    return items + [i]


def pair(value: tuple[object, object]) -> list[object]:
    a, b = value
    return [b, a]


def two(value: Iterable[object]) -> list[object]:
    a, b = value
    return [b, a]


def none(value: Iterable[object]) -> None:
    () = value
    [] = value


def one(value: Iterable[object]) -> object:
    [a] = value
    return a


def numbers(value: list[int]) -> int:
    a, b = value
    for _ in range(3):
        a, b = b, a + b
    return b


def middle(value: Iterable[object]) -> list[object]:
    first, *rest, last = value
    print(len(rest))
    return [first, rest, last]


def head(value: Iterable[object]) -> list[object]:
    first, *rest = value
    rest.append(first)
    return rest


def tail(value: Iterable[object]) -> list[object]:
    *rest, last = value
    return [rest, last]


def everything(value: Iterable[object]) -> list[object]:
    [*rest] = value
    return rest


def display_star(x: int) -> list[object]:
    a, *b = x, x * 1000, x
    c, *d = [x]
    return [a, b, c, d]


def nested(value: tuple[tuple[int, int], list[int]]) -> list[object]:
    (a, b), [c, *d] = value
    (e, f), g = (b, a), c
    h, (i, (j, k)) = a, (b, (c, a))
    return [a, b, c, d, e, f, g, h, i, j, k]


def noisy_nested(value: Iterable[Iterable[object]]) -> None:
    (a, b), c = value
    print("stored")
    a = None
    b = None


def chain(value: list[int]) -> list[object]:
    x = a, b = c = value
    d = (e, f) = [g, h] = a, b
    return [x is value, c is value, a, b, d, e, f, g, h]


def chain_steps() -> None:
    a, b = (c, d) = (Noisy("a"), Noisy("b"))
    print("chained", a is c, b is d)
    a = c = None
    b = d = None


def store_order(slots: list[Slots]) -> None:
    at(slots, 0).first, at(slots, 1)[say("key")] = say("a"), say("b")
    at(slots, 0)[say("x")], at(slots, 1).first, b = [say("a"), say("b"), say("c")]
    print(b)


def refuse(slots: Slots) -> None:
    a = Noisy("old a")
    a, slots.refused, b, c = Noisy("1"), Noisy("2"), Noisy("3"), Noisy("4")


def refuse_item(slots: Slots) -> None:
    a = Noisy("old a")
    a, slots["refused"], b, c = Steps(4)


def refuse_swap(slots: Slots) -> None:
    slots["refused"], b, c = Noisy("1"), Noisy("2"), Noisy("3")


def refuse_nested(slots: Slots) -> None:
    (slots["refused"], b), c = (Noisy("1"), Noisy("2")), Noisy("3")


def caught_store(slots: Slots) -> None:
    a = "old a"
    b = "old b"
    try:
        a, slots.refused, b = "new a", 1, "new b"
    except AttributeError as error:
        print(a, b, repr(error))


def fail_evaluating() -> None:
    a, b, c = Noisy("1"), Noisy("2"), int("x")


def unbound(flag: bool) -> None:
    if flag:
        b = 1
    a, b = b, say("evaluated")


def drop_two() -> None:
    a = Noisy("old a")
    b = Noisy("old b")
    a, b = Noisy("a"), Noisy("b")
    print("stored")
    a, b = b, a
    print("swapped")
    b, a = None, None
    print("cleared")


def drop_three() -> None:
    a = Noisy("old a")
    b = Noisy("old b")
    c = Noisy("old c")
    a, b, c = Noisy("a"), Noisy("b"), Noisy("c")
    print("stored")
    a, b, c = 1, 2, None
    print("cleared")


def drop_lines() -> None:
    a = Noisy("old a")
    b = Noisy("old b")
    (a,
     b) = say("a"), say("b")
    print("stored")


def drop_list() -> None:
    a = Noisy("old a")
    b = Noisy("old b")
    a, b = [say("a"), say("b")]
    print("stored")


def drop_four() -> None:
    a = Noisy("old a")
    b = Noisy("old b")
    a, b, c, d = say("a"), say("b"), say("c"), say("d")
    print("stored")


# Releases fold different items into constants, which decides the order.
def drop_constants() -> None:
    a = Noisy("old a")
    b = Noisy("old b")
    a, b = 10**40, 0
    print("power")
    a = Noisy("old a")
    b = Noisy("old b")
    a, b = (1, 2)[0], 0
    print("subscript")
    a = Noisy("old a")
    b = Noisy("old b")
    a, b = -1000, 2 * 3
    print("arithmetic")
    a = Noisy("old a")
    b = Noisy("old b")
    a, b = "-" * 5000, f"{1}"
    print("text")


def drop_unpacked() -> None:
    a = Noisy("old a")
    b = Noisy("old b")
    a, b = Steps(2)
    print("stored")
    a = None
    b = None


def loops(table: dict[str, int], pairs: list[tuple[int, int]]) -> int:
    total = 0
    for key, value in table.items():
        total += len(key) * value
    for index, (left, right) in enumerate(pairs):
        if index == 5:
            break
        total += index * left - right
    else:
        total *= 2
    for left, right in zip(pairs, pairs[1:]):
        if left == right:
            continue
        total += left[0]
    for first, *rest in [(1, 2, 3), (4,)]:
        total += first + len(rest)
    return total


def loop_targets(slots: Slots, table: dict[str, int]) -> int:
    for slots.first in range(2):
        pass
    for slots[say("key")] in ["a", "b"]:
        pass
    for table["x"] in [1, 2, 3]:
        pass
    xs = [1000, 2000, 3000]
    for xs[0] in xs:
        print(xs[0])
    return table["x"]


def loop_errors(pairs: list[list[int]]) -> int:
    total = 0
    for left, right in pairs:
        total += left * right
    return total


def loop_steps() -> None:
    for a, b in [Steps(2), Steps(2)]:
        print("body")
        a = None
        b = None


def context(value: list[int]) -> None:
    try:
        raise KeyError("first")
    except KeyError:
        a, b = value


def multiline(value: list[int]) -> None:
    (
        a,
        b,
    ) = value


def identities(values: list[object]) -> None:
    print(values, [[x is y for y in values].index(True) for x in values])


def attempt(function: Callable[..., object], *args: object) -> None:
    try:
        print(function(*args))
    except Exception:
        # Later releases say how many items a list or tuple has, which the
        # calls below leave out.
        print(traceback.format_exc())


def attempt_type(function: Callable[..., object], *args: object) -> None:
    try:
        function(*args)
    except Exception as error:
        print(type(error).__name__)


def generate(count: int) -> Iterator[int]:
    for i in range(count):
        print("yield", i)
        yield i * 1000
    print("end")


print(fibonacci(10), fibonacci(100), gcd(2**80, 6**40), gcd(1071, 462))
identities([*rotate(1)])
identities([*rotate(2**70)])
identities(swap_numbers(7, 1.5))
identities(repeats(3))
identities(keeps(Keeper(5), 7))
identities(widens(3))
identities(constants())
identities(native_sort(3))
print(sort([5000, 3, 4000, 1, 2**70]), index_after_store([1, 2, 3], 1))
point = Point(1000, 2000)
x, y = point.x, point.y
point.swap()
print(point.x is y, point.y is x)

big = [10**20, 10**21]
print(numbers([1000, 2000]), numbers(big), numbers([True, 2]))
swapped = pair((big[0], big[1]))
print(swapped[0] is big[1], swapped[1] is big[0])
for value in [(1, 2), [1, 2], "ab", {"a": 1, "b": 2}, Items(), Doubled([1])]:
    attempt(two, value)
print(two(generate(2)), two(iter([1, 2])), two(map(str, [1, 2])))
print(two(Steps(2)))
attempt(none, [])
print(one([[]]), one({5}))
for value in [(1, 2), [1, 2, 3], "abcd", generate(5)]:
    attempt(middle, value)
print(head([1]), head((1, 2, 3)), tail("abc"), tail([1]), everything(()), everything({1: 2}))
rest = [1, 2]
print(everything(rest) is rest, display_star(4))
print(nested(((1, 2), [3, 4, 5])), chain([1000, 2000]))

for value in [[], [1], (1,), generate(1), generate(3), iter([1, 2, 3]), 5, None, Closed(), Slots]:
    attempt(two, value)
attempt(two, object())
attempt(two, Steps(1))
attempt(two, Steps(3))
attempt(two, Steps(3, 1))
attempt(two, Steps(3, 2))
for value in [[1, 2, 3], (1, 2, 3), {1: 1, 2: 2, 3: 3}]:
    attempt_type(two, value)
attempt_type(none, [1])
attempt_type(one, [1, 2])
attempt(none, 5)
attempt(one, "")
for value in [[], [1], generate(1), 5]:
    attempt(middle, value)
attempt(middle, Steps(1))
attempt(middle, Steps(4, 3))
attempt(middle, Steps(4))
attempt(middle, Steps(4, hint=-5))
attempt(head, [])
attempt(tail, [])
attempt(everything, 5)
attempt(numbers, [1])
attempt(noisy_nested, [Steps(2), Noisy("c")])
attempt(noisy_nested, [Noisy("first"), Noisy("second")])
attempt(nested, ((1,), [2]))
attempt(nested, ((1, 2), []))
attempt(chain, [1])
attempt(chain_steps)
slots = [Slots("zero"), Slots("one")]
attempt(store_order, slots)
attempt(refuse, slots[0])
attempt(refuse_item, slots[0])
attempt(refuse_swap, slots[0])
attempt(refuse_nested, slots[0])
attempt(caught_store, slots[0])
attempt(fail_evaluating)
attempt(unbound, True)
attempt(unbound, False)
for function in [drop_two, drop_three, drop_lines, drop_list, drop_four, drop_constants, drop_unpacked]:
    attempt(function)
print(loops({"a": 1, "bcd": 2}, [(1, 2), (3, 4), (3, 4)]), loops({}, [(1, 2)] * 6))
print(loop_targets(slots[0], {}))
print(loop_errors([[1, 2], [3, 4]]))
attempt(loop_errors, [[1, 2], [3]])
attempt(loop_steps)
attempt(context, [1])
attempt(multiline, [1])
loop_errors([[1, 2], [3]])


class Plain:
    def __init__(self, v: int) -> None:
        self.v = v


def nested_plain(xs: list[tuple[tuple[int, int], Plain]]) -> None:
    for (a, b), box in xs:
        print(a, b, box.v)
    (a, b), box = xs[0]
    print(a, b, box.v)


nested_plain([((1, 2), Plain(3))])
