import builtins
import sys
import traceback


def count(start: int, stop: int, step: int) -> list[int]:
    seen = []
    for i in range(start, stop, step):
        seen.append(i)
    return seen


def up_to(stop: int) -> list[int]:
    seen = []
    for i in range(stop):
        seen.append(i)
    return seen


def between(start: int, stop: int) -> list[int]:
    seen = []
    for i in range(start, stop):
        seen.append(i)
    return seen


# Bounds near the ends of a 64-bit integer, computed natively from a
# small `base`.
def edges(base: int) -> list[int]:
    half = base * base * base * base * 4
    top = half - 1 + half
    seen = []
    for i in range(top - 2, top):
        seen.append(i)
    for i in range(top - 1, top, 2):
        seen.append(i)
    for i in range(top, top - 5, -2):
        seen.append(i)
    for i in range(-top - 1, -top + 1):
        seen.append(i)
    for i in range(-top, top, top):
        seen.append(i)
    return seen


# Every use of one item is the same object, as in CPython.
def twice(start: int) -> list[int]:
    for i in range(start, start + 1):
        return [i, i]
    return []


def last(stop: int) -> int:
    for i in range(stop):
        pass
    return i


def search(stop: int, target: int) -> str:
    for i in range(stop):
        if i == target:
            break
    else:
        return f"no {target} below {stop}"
    return f"found {i}"


def skip(stop: int) -> int:
    total = 0
    for i in range(1, stop):
        if i % 3:
            continue
        total += i
    return total


# The loop target also holds a `str`.
def rebinds(stop: int) -> str:
    x = "none"
    for x in range(stop):
        pass
    return str(x)


def nested(rows: int, columns: int) -> int:
    total = 0
    for row in range(rows):
        for column in range(row, columns):
            total += row * column
    return total


def total(items: list[int]) -> int:
    s = 0
    for x in items:
        s += x
    return s


def grow(items: list[int]) -> int:
    for x in items:
        if x < 5:
            items.append(x + 1)
    return len(items)


def shrink(items: list[int]) -> list[int]:
    seen = []
    for x in items:
        seen.append(x)
        items.pop()
    return seen


def clear(items: list[str]) -> list[str]:
    seen = []
    for x in items:
        seen.append(x)
        items.clear()
    return seen


def first_negative(items: list[int]) -> str:
    for x in items:
        if x < 0:
            break
    else:
        return "none"
    return f"first {x}"


class Doubled(list[int]):
    def __iter__(self):
        return iter([x * 2 for x in list.__iter__(self)])


class Finalized:
    def __init__(self, events: list[str]) -> None:
        self.events = events

    def __del__(self) -> None:
        self.events.append("del")


class Empty(Finalized):
    def __iter__(self) -> "Empty":
        return self

    def __next__(self) -> int:
        raise StopIteration


# The loop lets go of its iterable once it runs out, before `else`. Each
# holder passes the loop its only reference to the iterable.
def release_list(holder: list[list[Finalized]], events: list[str]) -> list[str]:
    for x in holder.pop():
        x = None
    else:
        events.append("else")
    return events


def release_iterator(holder: list[Empty], events: list[str]) -> list[str]:
    for _ in holder.pop():
        pass
    else:
        events.append("else")
    return events


class Small(int):
    def __index__(self) -> int:
        return 1


def report(call):
    try:
        print(call())
    except Exception as e:
        print(traceback.format_exc())
        tb = e.__traceback__
        while tb is not None:
            print(tb.tb_frame.f_code.co_name, tb.tb_lineno)
            tb = tb.tb_next


report(lambda: up_to(5))
report(lambda: up_to(0))
report(lambda: up_to(-3))
report(lambda: between(-3, 3))
report(lambda: between(3, -3))
report(lambda: count(0, 10, 3))
report(lambda: count(10, 0, -3))
report(lambda: count(-5, 5, -1))
report(lambda: count(0, 10, 10**20))
report(lambda: count(2**70, 2**70 + 3, 1))
report(lambda: count(-(2**70), -(2**70) - 6, -2))
report(lambda: count(Small(0), Small(5), Small(2)))
report(lambda: count(True, 4, True))
report(lambda: count(0, 3, 0))
report(lambda: edges(2**15))
pair = twice(1000)
report(lambda: (pair, pair[0] is pair[1]))
report(lambda: last(4))
report(lambda: last(0))
report(lambda: search(10, 7))
report(lambda: search(5, 7))
report(lambda: skip(20))
report(lambda: rebinds(3))
report(lambda: rebinds(0))
report(lambda: nested(4, 6))
report(lambda: total([1, 2, 3]))
report(lambda: total([]))
report(lambda: total(Doubled([1, 2, 3])))
report(lambda: grow([0, 3]))
report(lambda: shrink([1, 2, 3, 4, 5]))
report(lambda: clear(["a", "b"]))
report(lambda: first_negative([3, -1, -2]))
report(lambda: first_negative([3]))
events = []
report(lambda: release_list([[Finalized(events)]], events))
events = []
report(lambda: release_iterator([Empty(events)], events))
report(lambda: total([1, "two"]))  # type: ignore[list-item]
# A native loop calls whatever `range` names when it runs, as CPython does.
real_range = builtins.range
builtins.range = lambda *bounds: ["builtin", *bounds]
report(lambda: up_to(3))
builtins.range = real_range
globals()["range"] = lambda *bounds: ["global", *bounds]
report(lambda: up_to(3))
del globals()["range"]
report(lambda: up_to(3))
sys.stdout.flush()
count(5, 0, 0)
