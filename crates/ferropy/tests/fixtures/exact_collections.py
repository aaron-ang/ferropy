# Native functions that append to lists, index them, and read and write
# dicts, called from a top level that runs from source with exact lists
# and dicts, with subclasses that override the methods, and with keys whose
# hashing and comparison run Python code. Results and tracebacks compare
# with CPython's.
import builtins
import traceback
from collections.abc import Iterator


class Loud(list[int]):
    def append(self, item: int) -> None:
        print("append", item)
        super().append(item * 10)

    def __getitem__(self, index):
        print("getitem", index)
        return super().__getitem__(index)

    def __len__(self) -> int:
        return 99


class Defaulting(dict[object, int]):
    def get(self, key, default=None):
        print("get", key, default)
        return -1

    def __getitem__(self, key):
        print("getitem", key)
        return super().__getitem__(key)

    def __setitem__(self, key, value):
        print("setitem", key, value)
        super().__setitem__(key, value * 2)


class Missing(dict[object, int]):
    def __missing__(self, key):
        return 0


# A key whose hashing and comparison print, and whose comparison may raise.
class Key:
    def __init__(self, name: str, fail: bool = False) -> None:
        self.name = name
        self.fail = fail

    def __hash__(self) -> int:
        print("hash", self.name)
        return 1

    def __eq__(self, other: object) -> bool:
        print("eq", self.name)
        if self.fail:
            raise ValueError("cannot compare")
        return isinstance(other, Key) and other.name == self.name

    def __repr__(self) -> str:
        return f"Key({self.name})"


class Unhashable:
    __hash__ = None


def build(items: list[int], n: int) -> list[int]:
    for i in range(n):
        items.append(i * i)
    return items


def index(items: list[int], i: int) -> int:
    return items[i]


def index_object(items: list[object], i: int) -> object:
    return items[i]


def index_bool(items: list[int], flag: bool) -> int:
    return items[flag]


def slice_of(items: list[int]) -> list[int]:
    return items[1:3]


def bump_item(items: list[int], i: int) -> list[int]:
    items[i] += 1
    return items


def lookup(table: dict[object, int], key: object) -> int:
    return table[key]


def store(table: dict[object, int], key: object, value: int) -> dict[object, int]:
    table[key] = value
    return table


def get(table: dict[object, int], key: object) -> int | None:
    return table.get(key)


def get_default(table: dict[object, int], key: object) -> int:
    return table.get(key, 0)


def count(table: dict[object, int], keys: list[object]) -> dict[object, int]:
    for key in keys:
        table[key] = table.get(key, 0) + 1
    return table


def bump(table: dict[object, int], key: object) -> dict[object, int]:
    table[key] += 1
    return table


def sizes(items: list[int], table: dict[object, int]) -> int:
    return len(items) * 100 + len(table)


def fake_len(value: object) -> int:
    print("fake len", value)
    return -1


def failing_len(value: object) -> int:
    raise ValueError(f"no length for {value!r}")


original_len = builtins.len


def rebound(replacement, call):
    # The traceback module calls `len`, so restore it before reporting.
    if replacement is None:
        del builtins.len
    else:
        builtins.len = replacement
    try:
        return call()
    finally:
        builtins.len = original_len


def heads(iterators: list[Iterator[int]]) -> list[int]:
    items: list[int] = []
    for iterator in iterators:
        items.append(next(iterator))
    return items


def head(iterator: Iterator[int] | None) -> int:
    if iterator is None:
        return -1
    return next(iterator)


def held(iterators: dict[str, Iterator[int]], key: str) -> Iterator[int]:
    return iterators[key]


def ticks() -> Iterator[int]:
    try:
        yield 1
        yield 2
    finally:
        print("closed")


def report(call):
    try:
        print(call())
    except Exception as e:
        print(traceback.format_exc())
        print(repr(e), e.args)
        tb = e.__traceback__
        while tb is not None:
            print(tb.tb_frame.f_code.co_name, tb.tb_lineno)
            tb = tb.tb_next


report(lambda: build([], 4))
report(lambda: build(Loud(), 3))
for i in [0, 2, -1, -3, 3, -4, 2**40, -(2**40), 2**70]:
    report(lambda: index([1, 2, 3], i))
report(lambda: index(Loud([1, 2, 3]), -1))
report(lambda: index_object(["a", None], 1))
report(lambda: index_bool([5, 6], True))
report(lambda: slice_of([1, 2, 3, 4]))
report(lambda: bump_item([1, 2], -1))
report(lambda: bump_item([1, 2], 2))
report(lambda: lookup({"a": 1}, "a"))
report(lambda: lookup({"a": 1}, "b"))
report(lambda: lookup({}, (1, 2)))
report(lambda: lookup({}, ()))
report(lambda: lookup({}, None))
report(lambda: lookup({}, [1]))
report(lambda: lookup({}, Unhashable()))
report(lambda: lookup({Key("a"): 1}, Key("a")))
report(lambda: lookup({Key("a"): 1}, Key("b", fail=True)))
report(lambda: lookup(Defaulting(a=1), "a"))
report(lambda: lookup(Missing(), "a"))
report(lambda: store({}, "a", 1))
report(lambda: store({}, [1], 1))
report(lambda: store({Key("a"): 1}, Key("a"), 2))
report(lambda: store(Defaulting(), "a", 1))
report(lambda: get({"a": 1}, "a"))
report(lambda: get({"a": 1}, "b"))
report(lambda: get({}, [1]))
report(lambda: get({Key("a"): 1}, Key("b", fail=True)))
report(lambda: get(Defaulting(), "a"))
report(lambda: get_default({"a": 1}, "a"))
report(lambda: get_default({}, "a"))
report(lambda: get_default({}, {}))
report(lambda: get_default(Defaulting(), "a"))
report(lambda: get_default(Missing(), "a"))
report(lambda: count({}, ["a", "b", "a", Key("c"), Key("c")]))
report(lambda: count(Defaulting(), ["a"]))
report(lambda: bump({"a": 1}, "a"))
report(lambda: bump({}, "a"))
report(lambda: bump(Missing(), "a"))
report(lambda: sizes([1, 2], {"a": 1}))
report(lambda: sizes(Loud(), {}))
try:
    raise RuntimeError("handled")
except RuntimeError:
    report(lambda: lookup({}, "context"))
report(lambda: rebound(fake_len, lambda: sizes([1, 2], {"a": 1})))
report(lambda: rebound(failing_len, lambda: sizes([1, 2], {"a": 1})))
report(lambda: rebound(None, lambda: sizes([1, 2], {"a": 1})))
report(lambda: sizes([1, 2], {"a": 1}))
globals()["len"] = fake_len
report(lambda: sizes([1, 2], {"a": 1}))
del globals()["len"]
report(lambda: sizes([1, 2], {"a": 1}))
shared = iter([1, 2, 3])
report(lambda: heads([shared, shared, ticks()]))
report(lambda: (head(None), head(shared)))
report(lambda: head(shared))
iterators = {"a": ticks()}
report(lambda: next(held(iterators, "a")))
report(lambda: held(iterators, "a") is iterators["a"])
iterators.clear()
