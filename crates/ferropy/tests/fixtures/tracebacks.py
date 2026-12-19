# Native functions that raise, called from a top level that runs from
# source. Each traceback, caught or not, compares with CPython's: the line
# of each entry, its text and its carets, and the frames' names.
import sys
import traceback

LATER = 1


# A mapping whose missing keys raise from source, below the native frame.
class Strict(dict[str, int]):
    def __missing__(self, key: str) -> int:
        raise LookupError(key)


# An object whose truth and `repr` raise.
class Unsure:
    def __bool__(self) -> bool:
        raise ValueError("unsure")

    def __repr__(self) -> str:
        raise ValueError("unrepresentable")


# An object that is true once, then raises.
class Flaky:
    def __init__(self) -> None:
        self.tested = False

    def __bool__(self) -> bool:
        if self.tested:
            raise ValueError("flaky")
        self.tested = True
        return True


def divide(a: int, b: int) -> int:
    return a // b


def fail(message: str) -> int:
    raise ValueError(message)


def lookup(table: dict[str, int], key: str) -> int:
    return table[key] * 2


def method(items: list[int]) -> int:
    return items.index(
        99
    )


def chained_method(items: list[int]) -> int:
    return (items
        .index(99))


def compare(a: list[object], b: list[object], c: list[object]) -> bool:
    return a < b < c


def loop(table: dict[str, int]) -> int:
    for key in table:
        table[key + "!"] = 1
    return len(table)


def augmented(a: int, b: int) -> int:
    a //= b
    return a


def store(items: list[int], value: int) -> None:
    items[5] = value


def bump(table: dict[str, int], key: str) -> None:
    table[key] += 1


# Native bodies take objects of any type as items of lists.
def negate(items: list[object]) -> bool:
    return not items[0]


def spin(items: list[object]) -> int:
    count = 0
    while items[0]:
        count += 1
    return count


def contains(table: dict[object, int], items: list[object]) -> bool:
    return items[0] in table


def chained_is(a: list[object], b: list[object], c: list[object]) -> bool:
    return a[0] is not b < c


def show(items: list[object]) -> str:
    return f"{items[0]!r}"


def parse(text: str) -> int:
    return int(text, base=10)


def table(items: list[object]) -> dict[object, int]:
    return {1: 1, items[0]: 2}


def missing_global() -> int:
    return LATER + 1


def formatted(x: int) -> str:
    return f"value: {x:bad}"


def nested(a: int) -> int:
    return divide(a, 0) + 1


def reraise(a: int) -> int:
    try:
        return a // 0
    except ZeroDivisionError:
        raise


def replace(a: int) -> int:
    try:
        return a // 0
    except ZeroDivisionError as e:
        raise ValueError("replaced") from e


# Keep the exception as the handler sees it.
def caught(a: int, errors: list[ZeroDivisionError]) -> None:
    try:
        print(a // 0)
    except ZeroDivisionError as e:
        errors.append(e)


def report(call):
    try:
        call()
    except Exception as e:
        print(traceback.format_exc())
        tb = e.__traceback__
        while tb is not None:
            print(tb.tb_frame.f_code.co_name, tb.tb_lineno)
            tb = tb.tb_next


report(lambda: divide(1, 0))
report(lambda: fail("failed"))
report(lambda: lookup({"a": 1}, "b"))
report(lambda: lookup(Strict(), "b"))
report(lambda: method([1, 2]))
report(lambda: chained_method([1, 2]))
report(lambda: compare([1], [2], ["c"]))
report(lambda: loop({"a": 1}))
report(lambda: augmented(1, 0))
report(lambda: store([1], 1))
report(lambda: bump({}, "k"))
report(lambda: negate([Unsure()]))
report(lambda: spin([Unsure()]))
report(lambda: spin([Flaky()]))
report(lambda: contains({}, [[]]))
report(lambda: chained_is([1], [1], ["c"]))
report(lambda: show([Unsure()]))
report(lambda: parse("x"))
report(lambda: table([[]]))
del LATER
report(lambda: missing_global())
report(lambda: formatted(1))
report(lambda: nested(1))
report(lambda: reraise(1))
errors = []
caught(1, errors)
print("".join(traceback.format_exception(errors[0])))
sys.stdout.flush()
replace(1)
